//! Saving panes, and starting saved and exited ones again.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use octo_protocol::{AgentState, PaneId, Size, SpawnRequest, WorkspaceId, WorkspaceInfo};

use super::spawn::{Resolved, program_name, resolve_command};
use super::{CoreError, Engine, EngineEvent};
use crate::manifest::{SavedPane, SavedWorkspace, SavedWorktree};
use crate::pane::{Pane, PaneState};
use crate::profile::{self, AgentProfile};
use crate::sync::lock;
use crate::worktree::{self, Worktree};

/// A resumed agent that fails sooner than this is started again from scratch.
const RESUME_GRACE: Duration = Duration::from_secs(2);

/// The identity a restarted pane takes over from the one it replaces.
pub(super) struct Reuse {
    pub id: PaneId,
    /// The old pane's last sequence number, so that the new one counts on and
    /// clients don't drop its output as already seen.
    pub seq: u64,
    /// Clients send a size only when a tile changes, so it carries over.
    pub size: Size,
    /// The pane keeps its place in the list.
    pub order: u32,
}

impl Engine {
    /// What it takes to start the current panes again.
    pub fn saved(&self) -> (Vec<SavedWorkspace>, Vec<SavedPane>) {
        let (infos, auto_named) = {
            let workspaces = lock(&self.inner.workspaces);
            // In the user's order, which a restore keeps by numbering them anew.
            let infos = Self::in_order(&workspaces);
            (infos, lock(&self.inner.auto_named).clone())
        };
        let index: BTreeMap<WorkspaceId, usize> =
            infos.iter().enumerate().map(|(i, w)| (w.id, i)).collect();
        let workspaces = infos
            .into_iter()
            .map(|w| SavedWorkspace {
                auto_named: auto_named.contains(&w.id),
                name: w.name,
                cwd: w.cwd,
            })
            .collect();
        // In the user's order, which a restore keeps by numbering them anew.
        let mut list = self.pane_list();
        list.sort_by_cached_key(|pane| (lock(&pane.state).info.order, pane.id));
        let panes = list
            .iter()
            .map(|pane| {
                let st = lock(&pane.state);
                let workspace = index.get(&st.info.workspace).copied().unwrap_or(0);
                saved_pane(pane, &st, workspace)
            })
            .collect();
        (workspaces, panes)
    }

    /// Starts an exited pane's command again in its place: same id, name,
    /// workspace and worktree. The agent's conversation is resumed where
    /// possible, unless `fresh`. A failure leaves the exited pane as it was.
    pub fn restart(&self, pane: PaneId, fresh: bool) -> Result<(), CoreError> {
        // Taken out without `PaneRemoved`, so clients keep its place.
        let old = {
            let mut panes = lock(&self.inner.panes);
            let target = panes.get(&pane).ok_or(CoreError::NoSuchPane(pane))?;
            if !lock(&target.state).info.state.is_exited() {
                return Err(CoreError::NotExited(pane));
            }
            panes.remove(&pane).ok_or(CoreError::NoSuchPane(pane))?
        };
        // Its reader may still be about to report the exit.
        old.closed.store(true, Ordering::SeqCst);

        let (mut saved, workspace, reuse) = {
            let st = lock(&old.state);
            let reuse = Reuse {
                id: pane,
                seq: st.seq,
                size: st.emulator.size(),
                order: st.info.order,
            };
            (saved_pane(&old, &st, 0), st.info.workspace, reuse)
        };
        if fresh {
            saved.agent_session = None;
        }
        match self.restore_into(&saved, workspace, Some(reuse)) {
            Ok(_) => Ok(()),
            // Its workspace was closed meanwhile, which would have closed it too.
            Err(e @ CoreError::NoSuchWorkspace(_)) => {
                let _ = self.inner.events.send(EngineEvent::PaneRemoved(pane));
                Err(e)
            }
            Err(e) => {
                old.closed.store(false, Ordering::SeqCst);
                lock(&self.inner.panes).entry(pane).or_insert(old);
                Err(e)
            }
        }
    }

    /// Replaces the default workspace with the saved ones, numbered from 1 in
    /// order, and returns their ids. An empty list keeps the default. Meant
    /// for startup, before any pane exists.
    pub fn restore_workspaces(&self, saved: &[SavedWorkspace]) -> Vec<WorkspaceId> {
        let mut workspaces = lock(&self.inner.workspaces);
        if saved.is_empty() {
            return workspaces.keys().copied().collect();
        }
        workspaces.clear();
        let mut auto_named = lock(&self.inner.auto_named);
        auto_named.clear();
        let mut ids = Vec::with_capacity(saved.len());
        for (i, ws) in (1u32..).zip(saved) {
            let id = WorkspaceId(i);
            let info = WorkspaceInfo {
                id,
                name: ws.name.clone(),
                cwd: ws.cwd.clone(),
                order: i,
            };
            workspaces.insert(id, info);
            if ws.auto_named {
                auto_named.insert(id);
            }
            ids.push(id);
        }
        self.inner
            .next_workspace
            .store(ids.len() as u32 + 1, Ordering::SeqCst);
        ids
    }

    /// Starts a saved pane again, in its old worktree if it had one, resuming
    /// the agent's conversation where possible. If the resumed agent fails at
    /// once, it is restarted fresh under the same id.
    pub fn restore(&self, saved: &SavedPane, workspace: WorkspaceId) -> Result<PaneId, CoreError> {
        self.restore_into(saved, workspace, None)
    }

    /// [`Engine::restore`], in the place of the pane named by `reuse`.
    fn restore_into(
        &self,
        saved: &SavedPane,
        workspace: WorkspaceId,
        reuse: Option<Reuse>,
    ) -> Result<PaneId, CoreError> {
        let req = SpawnRequest {
            workspace: Some(workspace),
            command: saved.command.clone(),
            name: Some(saved.name.clone()),
            cwd: saved.cwd.clone(),
            ..SpawnRequest::profile(&saved.profile)
        };
        let (workspace, cwd) = Self::resolve_workspace(&lock(&self.inner.workspaces), &req)?;
        let req = SpawnRequest {
            cwd,
            workspace: Some(workspace),
            ..req
        };
        let config = &self.inner.config;
        let Resolved {
            mut command, env, ..
        } = resolve_command(&req, &config.profiles, config.agent_hooks.as_deref())?;
        let resume = resume_command(saved, &config.profiles, &command);
        let resumed = !resume.is_empty();
        command.extend(resume);

        // Runs git, so the workspaces aren't locked.
        let worktree = saved
            .worktree
            .as_ref()
            .map(worktree::reattach)
            .transpose()
            .map_err(|e| CoreError::Worktree(e.to_string()))?;
        // A failure leaves the worktree alone: it may hold work.
        let name = saved.name.clone();
        let id = self.start_pane(&req, command, env, name, worktree, Some(saved), reuse)?;
        if resumed {
            self.watch_resume(id)?;
        }
        Ok(id)
    }

    /// Starts a shell in every worktree under `repos` whose path isn't in
    /// `known`, so that its work can be reviewed, merged or discarded.
    pub fn restore_orphans(
        &self,
        repos: &[PathBuf],
        known: &[PathBuf],
    ) -> Vec<Result<PaneId, CoreError>> {
        let mut results = Vec::new();
        let workspace = self.workspaces().first().map_or(WorkspaceId(1), |w| w.id);
        for repo in repos {
            match worktree::orphans(repo, known) {
                Ok(found) => {
                    results.extend(found.iter().map(|wt| self.restore(&orphan(wt), workspace)))
                }
                Err(e) => {
                    results.push(Err(CoreError::Worktree(format!("{}: {e}", repo.display()))))
                }
            }
        }
        results
    }

    /// Restarts pane `id` with a fresh agent if resuming fails.
    fn watch_resume(&self, id: PaneId) -> Result<(), CoreError> {
        let engine = self.clone();
        // Tells this run of the pane from a later one under the same id.
        let spawned_at = lock(&self.pane(id)?.state).info.spawned_at;
        std::thread::Builder::new()
            .name(format!("octo-pane-{id}-resume"))
            .spawn(move || {
                let deadline = Instant::now() + RESUME_GRACE;
                while Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(50));
                    let Ok(pane) = engine.pane(id) else {
                        continue; // Closed, or being restarted.
                    };
                    let (state, current) = {
                        let st = lock(&pane.state);
                        (st.info.state, st.info.spawned_at)
                    };
                    if current != spawned_at {
                        return;
                    }
                    let AgentState::Exited { code } = state else {
                        continue;
                    };
                    if code != Some(0) {
                        tracing::warn!(pane = %id, "resume failed, starting fresh");
                        if let Err(e) = engine.restart(id, true) {
                            tracing::error!(pane = %id, "restart failed: {e}");
                        }
                    }
                    return;
                }
            })?;
        Ok(())
    }
}

/// What it takes to start `pane` again, in the `workspace`th saved workspace.
fn saved_pane(pane: &Pane, st: &PaneState, workspace: usize) -> SavedPane {
    SavedPane {
        name: st.info.name.clone(),
        profile: st.profile.clone(),
        command: st.requested_command.clone(),
        cwd: st.info.cwd.clone(),
        worktree: pane.worktree.as_ref().map(SavedWorktree::from),
        agent_session: st.agent_session.clone(),
        workspace,
        pr: st.info.pr.clone(),
        issue: st.info.issue,
        pinned: st.info.pinned,
    }
}

/// The arguments that make `command` take up the saved conversation. Empty if
/// there is none to resume.
pub(super) fn resume_command(
    saved: &SavedPane,
    profiles: &[AgentProfile],
    command: &[String],
) -> Vec<String> {
    let profile = profile::resolve(profiles, &saved.profile);
    let (Some(session), Some(profile)) = (&saved.agent_session, profile) else {
        return Vec::new();
    };
    // A custom command is only resumed if it runs the profile's program and
    // doesn't already say which conversation to continue.
    if !saved.command.is_empty()
        && (profile::picks_own_session(profile.hooks, command)
            || program_name(&saved.command) != program_name(&profile.command))
    {
        return Vec::new();
    }
    profile::resume_args(profile.hooks, session)
}

/// A shell pane for a worktree that no saved pane owns.
fn orphan(wt: &Worktree) -> SavedPane {
    let name = wt.path.file_name().unwrap_or_default();
    SavedPane {
        name: name.to_string_lossy().into_owned(),
        profile: "shell".to_owned(),
        command: Vec::new(),
        cwd: None,
        worktree: Some(wt.into()),
        agent_session: None,
        workspace: 0,
        pr: None,
        issue: None,
        pinned: false,
    }
}
