//! Pull requests, issues, and what the welcome screen says about a folder.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use octo_protocol::{
    GithubStatus, IssueSummary, PaneId, PrFeedback, PrState, PullRequest, RepoInfo, SpawnRequest,
};

use super::review::{refuse_busy, worktree_error, worktree_of};
use super::{CoreError, Engine, is_current};
use crate::pane::Pane;
use crate::profile::{self, PromptMode};
use crate::sync::lock;
use crate::worktree::{self, Cleanup};
use crate::{issue, launch, pr};

/// Marks a pane as having a pull request on its way until dropped.
pub(super) struct Publishing<'a> {
    pub panes: &'a Mutex<BTreeSet<PaneId>>,
    pub pane: PaneId,
}

impl<'a> Publishing<'a> {
    /// `None` if the pane already has one on its way.
    pub(super) fn start(panes: &'a Mutex<BTreeSet<PaneId>>, pane: PaneId) -> Option<Self> {
        // Not `then_some`: a guard made and dropped would unmark the other one.
        lock(panes).insert(pane).then(|| Publishing { panes, pane })
    }
}

impl Drop for Publishing<'_> {
    fn drop(&mut self) {
        lock(self.panes).remove(&self.pane);
    }
}

impl Engine {
    /// The open GitHub issues of the repository at `cwd`. Runs `gh`, so it
    /// can take a while.
    pub fn list_issues(&self, cwd: Option<&str>) -> Result<Vec<IssueSummary>, CoreError> {
        let dir = existing_dir(cwd)?;
        issue::list(&self.inner.config.gh, &dir).map_err(worktree_error)
    }

    /// What can be told about `cwd` without the network; nothing for a folder
    /// that isn't there. Runs git, so it can take a while.
    pub fn repo_info(&self, cwd: &str) -> RepoInfo {
        match existing_dir(Some(cwd)) {
            Ok(dir) => launch::repo_info(&dir, &self.inner.config.profiles),
            Err(_) => RepoInfo::default(),
        }
    }

    /// What GitHub says about the repository at `cwd`. Runs `gh`, so it can
    /// take a while.
    pub fn github_status(&self, cwd: &str) -> GithubStatus {
        match existing_dir(Some(cwd)) {
            Ok(dir) => launch::github_status(&self.inner.config.gh, &dir),
            Err(_) => GithubStatus::NoRemote,
        }
    }

    /// Fills `req` in from its issue: a worktree, the issue's name unless one
    /// was given, and the issue as the prompt, followed by the request's own.
    /// Runs `gh`, with no lock held.
    pub(super) fn with_issue(
        &self,
        req: SpawnRequest,
        number: u64,
    ) -> Result<SpawnRequest, CoreError> {
        let config = &self.inner.config;
        // Typed into a shell, lines that others wrote would run as commands.
        let argument = req.command.is_empty()
            && profile::resolve(&config.profiles, &req.profile)
                .is_some_and(|p| p.prompt == PromptMode::Argument);
        if !argument {
            return Err(CoreError::Issue(
                "the agent must take its prompt as an argument",
            ));
        }
        let cwd = {
            let workspaces = lock(&self.inner.workspaces);
            Self::resolve_workspace(&workspaces, &req)?.1
        };
        let dir = existing_dir(cwd.as_deref())?;
        let issue = issue::fetch(&config.gh, &dir, number).map_err(worktree_error)?;
        Ok(SpawnRequest {
            name: req.name.clone().or_else(|| Some(issue::slug(&issue))),
            prompt: Some(issue::prompt(&issue, req.prompt.as_deref())),
            worktree: true,
            ..req
        })
    }

    /// Pushes a pane's worktree, committing what is uncommitted first, and
    /// opens a pull request titled `title`. A pane that has one is pushed to it
    /// instead, and needs no title. Returns a notice.
    ///
    /// Refused while the agent is working, like [`update`](Self::update). Uses
    /// the network, so it can block for minutes.
    pub fn open_pr(&self, pane: PaneId, title: Option<&str>) -> Result<String, CoreError> {
        let refuse = |reason: String| Err(CoreError::Worktree(reason));
        let target = self.pane(pane)?;
        let wt = worktree_of(&target)?;
        let Some(_publishing) = Publishing::start(&self.inner.publishing, pane) else {
            return refuse("already pushing this pane".to_string());
        };
        let known = lock(&target.state).info.pr.clone();
        let title = title.map(str::trim).filter(|t| !t.is_empty());
        if known.is_none() && title.is_none() {
            return refuse("a pull request needs a title".to_string());
        }
        // Only the local step: the network must not hold up merges.
        let prepared = {
            let _merging = lock(&self.inner.merging);
            // It may have been merged or discarded while we waited.
            self.pane(pane)?;
            let (name, state) = {
                let st = lock(&target.state);
                (st.info.name.clone(), st.info.state)
            };
            refuse_busy(state)?;
            let prepared = pr::prepare(wt, &format!("{name} ({})", wt.branch));
            // Also after a failure, which may have left a commit.
            self.measure(&target, Instant::now());
            prepared.map_err(worktree_error)?
        };

        let gh = &self.inner.config.gh;
        let done = if let Some(known) = known {
            if !pr::push_again(gh, wt, &prepared, &known).map_err(worktree_error)? {
                self.set_pr(&target, None);
                return refuse(format!(
                    "PR #{} is no longer open; press P again to open a new one",
                    known.number
                ));
            }
            let done = format!("pushed to PR #{}: {}", known.number, known.url);
            self.set_pr(&target, Some(known));
            done
        } else {
            let title = title.unwrap_or_default();
            let issue = lock(&target.state).info.issue;
            let (opened, created) =
                pr::publish(gh, wt, &prepared, title, issue).map_err(worktree_error)?;
            let verb = if created { "opened" } else { "pushed to" };
            let done = format!("{verb} PR #{}: {}", opened.number, opened.url);
            self.set_pr(&target, Some(opened));
            done
        };
        let base = &prepared.base;
        Ok(match prepared.unpushed_base {
            0 => done,
            1 => format!("{done} (includes 1 unpushed commit of {base})"),
            n => format!("{done} (includes {n} unpushed commits of {base})"),
        })
    }

    /// Records the pane's pull request after a push, and forgets its status,
    /// which the push has outdated. Does nothing if the pane is gone.
    fn set_pr(&self, pane: &Pane, pr: Option<PullRequest>) {
        // Holding the map keeps this update ahead of any `PaneRemoved`.
        let panes = lock(&self.inner.panes);
        if !is_current(&panes, pane) {
            return;
        }
        let mut st = lock(&pane.state);
        st.pr_generation += 1;
        let outdated = st.info.pr_status.take().is_some();
        if outdated || st.info.pr != pr {
            st.info.pr = pr;
            self.publish(&st);
        }
    }

    /// Fetches what is wrong with a pane's pull request. Uses the network, so
    /// it blocks.
    pub fn pr_feedback(&self, pane: PaneId) -> Result<PrFeedback, CoreError> {
        let target = self.pane(pane)?;
        let wt = worktree_of(&target)?;
        let pr = pr_of(&target)?;
        pr::feedback(&self.inner.config.gh, wt, &pr).map_err(worktree_error)
    }

    /// Closes a pane whose pull request was merged, and removes its worktree
    /// and branch. Returns a notice.
    ///
    /// GitHub is asked again, so this blocks. Refused unless everything in the
    /// worktree is part of the merged pull request.
    pub fn clean_up_pr(&self, pane: PaneId) -> Result<String, CoreError> {
        let refuse = |reason: String| Err(CoreError::Worktree(reason));
        let target = self.pane(pane)?;
        let wt = worktree_of(&target)?;
        let pr = pr_of(&target)?;
        // A push under way could add to what is about to be deleted.
        let Some(_publishing) = Publishing::start(&self.inner.publishing, pane) else {
            return refuse("this pane is being pushed or cleaned up".to_string());
        };
        refuse_busy(lock(&target.state).info.state)?;
        let (status, pr_head) =
            pr::status(&self.inner.config.gh, wt, &pr).map_err(worktree_error)?;
        if status.state != PrState::Merged {
            return refuse(format!("PR #{} is not merged", pr.number));
        }

        let _merging = lock(&self.inner.merging);
        // It may have been merged, discarded or put to work while we waited.
        self.pane(pane)?;
        refuse_busy(lock(&target.state).info.state)?;
        if !worktree::is_clean(&wt.path).map_err(worktree_error)? {
            return refuse("the worktree has uncommitted changes".to_string());
        }
        let head = worktree::git(&wt.path, ["rev-parse", "HEAD"]).map_err(worktree_error)?;
        if !worktree::is_ancestor(&wt.path, &head, &pr_head) {
            return refuse(format!(
                "the worktree has commits that PR #{} doesn't",
                pr.number
            ));
        }
        self.remove(pane)?;
        let done = format!("removed {} after PR #{} was merged", wt.branch, pr.number);
        Ok(match worktree::cleanup_merged(wt, &head) {
            Cleanup::Removed => done,
            Cleanup::RemovedKeptBranch => format!("{done}; kept the branch"),
            Cleanup::KeptDirty => format!(
                "closed the pane; kept worktree {} (uncommitted changes)",
                wt.path.display()
            ),
        })
    }

    /// Asks GitHub where every unmerged pull request stands. Runs `gh`, so it
    /// blocks.
    pub fn refresh_prs(&self) {
        for pane in self.pane_list() {
            self.poll_pr(&pane);
        }
    }

    /// Polls one pane's pull request, keeping the old status if that fails.
    fn poll_pr(&self, pane: &Pane) {
        let Some(wt) = &pane.worktree else {
            return;
        };
        if lock(&self.inner.publishing).contains(&pane.id) {
            return;
        }
        let (pr, generation) = {
            let st = lock(&pane.state);
            let merged = st
                .info
                .pr_status
                .is_some_and(|s| s.state == PrState::Merged);
            match &st.info.pr {
                Some(pr) if !merged => (pr.clone(), st.pr_generation),
                _ => return,
            }
        };
        // No lock is held while `gh` runs.
        let status = match pr::status(&self.inner.config.gh, wt, &pr) {
            Ok((status, _)) => status,
            Err(e) => {
                tracing::debug!(pane = %pane.id, "PR not polled: {e}");
                return;
            }
        };
        // Holding the map keeps this update ahead of any `PaneRemoved`.
        let panes = lock(&self.inner.panes);
        if !is_current(&panes, pane) {
            return;
        }
        let mut st = lock(&pane.state);
        if st.pr_generation == generation && st.info.pr_status != Some(status) {
            st.info.pr_status = Some(status);
            self.publish(&st);
        }
    }
}

fn pr_of(pane: &Pane) -> Result<PullRequest, CoreError> {
    lock(&pane.state)
        .info
        .pr
        .clone()
        .ok_or_else(|| CoreError::Worktree("pane has no pull request".to_string()))
}

/// `cwd`, or else the daemon's own folder.
fn existing_dir(cwd: Option<&str>) -> Result<PathBuf, CoreError> {
    match cwd {
        Some(cwd) if !Path::new(cwd).is_dir() => Err(CoreError::NoSuchFolder(cwd.to_string())),
        Some(cwd) => Ok(PathBuf::from(cwd)),
        None => Ok(std::env::current_dir()?),
    }
}
