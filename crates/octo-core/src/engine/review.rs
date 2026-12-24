//! Reviewing a worktree's changes: measuring, diffing, merging, updating and discarding them.

use std::sync::Arc;
use std::time::Instant;

use octo_protocol::{AgentState, BaseStatus, PaneId, PrState};

use super::{CoreError, Engine, is_current};
use crate::overlap::{self, Work};
use crate::pace::{Refs, Stamp};
use crate::pane::Pane;
use crate::sync::lock;
use crate::worktree::{self, Cleanup, Worktree, WorktreeError};

/// Largest diff handed out, well under the protocol's frame limit.
const MAX_DIFF_BYTES: usize = 4 * 1024 * 1024;

impl Engine {
    /// The changes in a pane's worktree, and whether they were truncated.
    pub fn diff(&self, pane: PaneId) -> Result<(String, bool), CoreError> {
        let pane = self.pane(pane)?;
        worktree::diff(worktree_of(&pane)?, MAX_DIFF_BYTES)
            .map_err(|e| CoreError::Worktree(e.to_string()))
    }

    /// Squash-merges a pane's worktree into its base branch, then closes the
    /// pane. If the merge fails the pane keeps running. Returns a notice.
    ///
    /// Conflicts are undone and reported as [`CoreError::Conflict`];
    /// [`update`](Self::update) brings them into the worktree to be resolved.
    pub fn merge(&self, pane: PaneId) -> Result<String, CoreError> {
        let _merging = lock(&self.inner.merging);
        let target = self.pane(pane)?;
        let wt = worktree_of(&target)?;
        let name = lock(&target.state).info.name.clone();
        let message = format!("{name} ({})", wt.branch);
        let merged = worktree::squash_merge(wt, &message).map_err(worktree_error)?;
        // The merge is done, so a pane closed meanwhile is not an error.
        let _ = self.remove(pane);
        let base = wt.base_branch.as_deref().unwrap_or_default();
        let done = format!("merged {} into {base}", wt.branch);
        Ok(match worktree::cleanup_merged(wt, &merged) {
            Cleanup::Removed => done,
            Cleanup::RemovedKeptBranch => format!("{done}; kept the branch"),
            Cleanup::KeptDirty => format!(
                "{done}; kept worktree {} (uncommitted changes)",
                wt.path.display()
            ),
        })
    }

    /// Merges the base branch into a pane's worktree, committing what is
    /// uncommitted first. Returns a notice.
    ///
    /// Refused while the agent is working, as it could be editing the files.
    /// Conflicts stay in the worktree and are reported as
    /// [`CoreError::Conflict`].
    pub fn update(&self, pane: PaneId) -> Result<String, CoreError> {
        let _merging = lock(&self.inner.merging);
        let target = self.pane(pane)?;
        let wt = worktree_of(&target)?;
        let (name, state) = {
            let st = lock(&target.state);
            (st.info.name.clone(), st.info.state)
        };
        refuse_busy(state)?;
        let updated = worktree::update(wt, &format!("{name} ({})", wt.branch));
        // Also after a failure, which may have left conflicts or a commit.
        self.measure(&target, Instant::now());
        let base = wt.base_branch.as_deref().unwrap_or_default();
        Ok(match updated.map_err(worktree_error)? {
            0 => format!("{} is up to date with {base}", wt.branch),
            1 => format!("merged 1 commit from {base} into {}", wt.branch),
            n => format!("merged {n} commits from {base} into {}", wt.branch),
        })
    }

    /// Closes a pane and deletes its worktree and branch, **including any work
    /// in them**. Returns a notice.
    pub fn discard(&self, pane: PaneId) -> Result<String, CoreError> {
        let target = self.pane(pane)?;
        let wt = worktree_of(&target)?;
        self.remove(pane)?;
        worktree::discard(wt).map_err(|e| CoreError::Worktree(e.to_string()))?;
        Ok(format!("discarded {}", wt.branch))
    }

    /// Re-measures the changes of every worktree that may have new ones and
    /// where it stands against its base branch, then which of them change the
    /// same files. A worktree without a sign of work is measured only now and
    /// then. Runs git, so it blocks.
    pub fn refresh_changes(&self) {
        self.refresh_changes_at(Instant::now());
    }

    pub(super) fn refresh_changes_at(&self, now: Instant) {
        for pane in self.pane_list() {
            let Some(wt) = &pane.worktree else {
                continue;
            };
            let (seq, working) = {
                let st = lock(&pane.state);
                (st.seq, st.info.state == AgentState::Working)
            };
            let stamp = Stamp::read(wt);
            let due = lock(&pane.pace).due(now, seq, working, stamp.as_ref());
            if due {
                self.measure(&pane, now);
            }
        }
        self.refresh_overlaps();
    }

    /// Compares the measured paths of worktrees on the same base branch. A
    /// merged pull request's work can't collide anymore, so it is left out.
    fn refresh_overlaps(&self) {
        let panes = self.pane_list();
        let work: Vec<Work> = panes
            .iter()
            .filter_map(|pane| {
                let wt = pane.worktree.as_ref()?;
                let base_branch = wt.base_branch.clone()?;
                let st = lock(&pane.state);
                let merged = st
                    .info
                    .pr_status
                    .is_some_and(|s| s.state == PrState::Merged);
                (!merged).then(|| Work {
                    pane: pane.id,
                    repo: wt.repo.clone(),
                    base_branch,
                    files: st.changed_files.clone(),
                })
            })
            .collect();
        // No lock is held while comparing.
        let mut found = overlap::find(&work, &self.inner.config.overlap_ignore);
        // Holding the map keeps these updates ahead of any `PaneRemoved`.
        let map = lock(&self.inner.panes);
        for pane in &panes {
            if !is_current(&map, pane) {
                continue;
            }
            let mut overlaps = found.remove(&pane.id).unwrap_or_default();
            overlaps.retain(|overlap| map.contains_key(&overlap.pane));
            let mut st = lock(&pane.state);
            if st.info.overlaps != overlaps {
                st.info.overlaps = overlaps;
                self.publish(&st);
            }
        }
    }

    /// Measures one pane's worktree, keeping the old value of what can't be told.
    pub(super) fn measure(&self, pane: &Pane, now: Instant) {
        let Some(wt) = &pane.worktree else {
            return;
        };
        let failed = |e: &worktree::WorktreeError| {
            tracing::debug!(pane = %pane.id, "not measured: {e}");
        };
        // Read before git is asked, so a change meanwhile isn't missed.
        let stamp = Stamp::read(wt);
        let kept = lock(&pane.pace).refs(now, stamp.as_ref());
        let (fork, base) = match kept {
            Some(refs) => (refs.fork, Some(refs.base)),
            None => {
                let fork = worktree::fork_point(wt);
                let base = base_status(wt).inspect_err(failed).ok();
                if let Some(base) = base.clone() {
                    let fork = fork.clone();
                    lock(&pane.pace).keep(now, stamp, Refs { fork, base });
                }
                (fork, base)
            }
        };
        let measured = worktree::diff_stat(wt, &fork).inspect_err(failed).ok();
        // Holding the map keeps this update ahead of any `PaneRemoved`.
        let panes = lock(&self.inner.panes);
        if !is_current(&panes, pane) {
            return;
        }
        let mut st = lock(&pane.state);
        let mut changed = false;
        if let Some((stat, files)) = measured {
            let listed: Vec<String> = files.iter().take(overlap::MAX_FILES).cloned().collect();
            if st.info.changed_files != listed {
                st.info.changed_files = listed;
                changed = true;
            }
            st.changed_files = Arc::new(files);
            if st.info.changes != Some(stat) {
                st.info.changes = Some(stat);
                changed = true;
            }
        }
        if let Some(base) = base
            && st.info.base != base
        {
            st.info.base = base;
            changed = true;
        }
        if changed {
            self.publish(&st);
        }
    }
}

/// Refuses to commit under an agent that could be editing the files, or in a
/// pane that has exited.
pub(super) fn refuse_busy(state: AgentState) -> Result<(), CoreError> {
    let reason = match state {
        AgentState::Working => "the agent is working",
        AgentState::Exited { .. } => "the pane has exited",
        _ => return Ok(()),
    };
    Err(CoreError::Worktree(reason.to_string()))
}

pub(super) fn worktree_of(pane: &Pane) -> Result<&Worktree, CoreError> {
    pane.worktree
        .as_ref()
        .ok_or_else(|| CoreError::Worktree("pane has no worktree".to_string()))
}

pub(super) fn worktree_error(e: WorktreeError) -> CoreError {
    match e {
        WorktreeError::Conflict(files) => CoreError::Conflict { files },
        e => CoreError::Worktree(e.to_string()),
    }
}

/// `None` for a worktree without a base branch.
fn base_status(wt: &Worktree) -> Result<Option<BaseStatus>, WorktreeError> {
    let Some(branch) = &wt.base_branch else {
        return Ok(None);
    };
    Ok(Some(BaseStatus {
        branch: branch.clone(),
        behind: worktree::behind(wt)?,
        conflicts: worktree::unmerged(&wt.path)?,
    }))
}
