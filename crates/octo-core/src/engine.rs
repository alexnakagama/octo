//! The engine's types and what its parts share. Each part is a file in `engine/` with
//! its own `impl Engine`.

mod github;
mod input;
mod reports;
mod restore;
mod review;
mod spawn;
#[cfg(test)]
mod tests;
mod workspaces;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use octo_protocol::{PaneId, PaneInfo, PaneSize, Size, WorkspaceId, WorkspaceInfo};
use tokio::sync::broadcast;

use crate::agent::Heuristics;
use crate::overlap;
use crate::pane::{self, Pane, PaneState};
use crate::profile::{self, AgentProfile};
use crate::sync::lock;
use crate::term::StyledLine;
use crate::usage::UsageReader;
use crate::worktree::{self, Cleanup};

/// Longest activity text kept, in chars.
pub(crate) const MAX_ACTIVITY_CHARS: usize = 80;

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Exported to panes as `OCTO_SOCKET` so `octo hook` can reach the daemon.
    pub socket_path: Option<PathBuf>,
    /// Capacity of the event broadcast. Subscribers that fall further behind
    /// get `Lagged` and must resync from snapshots.
    pub event_capacity: usize,
    pub heuristics: Heuristics,
    /// octo executable used by injected agent hooks; None disables them.
    pub agent_hooks: Option<PathBuf>,
    /// The agents a pane can be spawned from, in menu order.
    pub profiles: Vec<AgentProfile>,
    /// The GitHub CLI used to open pull requests.
    pub gh: PathBuf,
    /// Changed files that don't count as overlapping between worktrees.
    pub overlap_ignore: Vec<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            socket_path: None,
            event_capacity: 4096,
            heuristics: Heuristics::default(),
            agent_hooks: None,
            profiles: profile::builtin(),
            gh: PathBuf::from("gh"),
            overlap_ignore: overlap::default_ignore(),
        }
    }
}

/// Full screen state of a pane at `seq`.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub pane: PaneId,
    pub seq: u64,
    pub size: Size,
    pub data: Arc<[u8]>,
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    Output {
        pane: PaneId,
        seq: u64,
        data: Arc<[u8]>,
    },
    /// The screen was reset (e.g. after a resize); replaces the mirror.
    Snapshot(Snapshot),
    PaneAdded(PaneInfo),
    PaneUpdated(PaneInfo),
    PaneRemoved(PaneId),
    WorkspaceAdded(WorkspaceInfo),
    WorkspaceUpdated(WorkspaceInfo),
    WorkspaceRemoved(WorkspaceId),
}

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("unknown agent profile `{0}`")]
    UnknownProfile(String),
    #[error("no command to run")]
    EmptyCommand,
    #[error("no such pane: {0}")]
    NoSuchPane(PaneId),
    #[error("pane {0} is still running")]
    NotExited(PaneId),
    #[error("no such workspace: {0}")]
    NoSuchWorkspace(WorkspaceId),
    #[error("the panes are in different workspaces")]
    OtherWorkspace,
    #[error("no such folder: {0}")]
    NoSuchFolder(String),
    #[error("a pane name cannot be empty")]
    EmptyName,
    #[error("cannot start from an issue: {0}")]
    Issue(&'static str),
    #[error("no conversation to catch up on yet")]
    NoConversation,
    #[error("cannot queue a prompt: {0}")]
    Queue(&'static str),
    /// The answer was meant for a prompt that is gone.
    #[error("the agent has moved on")]
    Stale,
    #[error("cannot close the last workspace")]
    LastWorkspace,
    #[error("worktree error: {0}")]
    Worktree(String),
    /// A merge stopped on these files.
    #[error("conflicts in {}", .files.join(", "))]
    Conflict { files: Vec<String> },
    #[error("pty error: {0}")]
    Pty(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// Writes what the pane's prompt queue has due. Returns whether `info`
/// changed. Takes the locked state so delivery can't race a hook.
fn deliver(pane: &Pane, st: &mut PaneState, now: Instant) -> bool {
    let (bytes, changed) = st.deliver(now);
    if let Some(bytes) = bytes {
        pane.send_input(bytes);
    }
    changed
}

/// The session engine. Cheap to clone; all clones share state.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

struct Inner {
    config: EngineConfig,
    /// Lock order: workspaces, then `auto_named`, then panes.
    workspaces: Mutex<BTreeMap<WorkspaceId, WorkspaceInfo>>,
    /// Workspaces octo may rename after a project: created without a name and
    /// never renamed since.
    auto_named: Mutex<BTreeSet<WorkspaceId>>,
    next_workspace: AtomicU32,
    panes: Mutex<BTreeMap<PaneId, Arc<Pane>>>,
    next_id: AtomicU32,
    size: Mutex<Size>,
    events: broadcast::Sender<EngineEvent>,
    /// Held while a worktree is created, so that two don't pick the same name.
    /// Not held together with any other lock.
    creating: Mutex<()>,
    /// Held while merging or updating: two merges into one checkout would undo
    /// each other.
    merging: Mutex<()>,
    /// Panes with a pull request on its way.
    publishing: Mutex<BTreeSet<PaneId>>,
}

impl Engine {
    pub fn new(config: EngineConfig) -> Self {
        let (events, _) = broadcast::channel(config.event_capacity.max(16));
        let main = WorkspaceInfo {
            id: WorkspaceId(1),
            name: "main".to_string(),
            cwd: None,
            order: 1,
        };
        Engine {
            inner: Arc::new(Inner {
                config,
                workspaces: Mutex::new(BTreeMap::from([(main.id, main)])),
                auto_named: Mutex::new(BTreeSet::new()),
                next_workspace: AtomicU32::new(2),
                panes: Mutex::new(BTreeMap::new()),
                next_id: AtomicU32::new(1),
                size: Mutex::new(Size::DEFAULT),
                events,
                creating: Mutex::new(()),
                merging: Mutex::new(()),
                publishing: Mutex::new(BTreeSet::new()),
            }),
        }
    }

    /// Subscribe before reading state (panes, snapshots) so no event is missed.
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.inner.events.subscribe()
    }

    pub fn profiles(&self) -> Vec<String> {
        let profiles = &self.inner.config.profiles;
        profiles.iter().map(|p| p.name.clone()).collect()
    }

    /// Renames a pane. The name is trimmed; an empty one is refused.
    pub fn rename_pane(&self, id: PaneId, name: String) -> Result<(), CoreError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::EmptyName);
        }
        let pane = self.pane(id)?;
        let mut st = lock(&pane.state);
        if st.info.name == name {
            return Ok(());
        }
        st.info.name = name.to_string();
        self.publish(&st);
        Ok(())
    }

    /// Pins a pane to the top of its workspace, or unpins it.
    pub fn pin_pane(&self, id: PaneId, pinned: bool) -> Result<(), CoreError> {
        let pane = self.pane(id)?;
        let mut st = lock(&pane.state);
        if st.info.pinned == pinned {
            return Ok(());
        }
        st.info.pinned = pinned;
        self.publish(&st);
        Ok(())
    }

    /// Moves `pane` to the place of `to`, a pane of the same workspace; those
    /// in between shift by one.
    pub fn move_pane(&self, pane: PaneId, to: PaneId) -> Result<(), CoreError> {
        // Held throughout, so that the order changes as one.
        let panes = lock(&self.inner.panes);
        let workspace_of = |id| {
            let found: &Arc<Pane> = panes.get(&id).ok_or(CoreError::NoSuchPane(id))?;
            Ok::<_, CoreError>(lock(&found.state).info.workspace)
        };
        let workspace = workspace_of(pane)?;
        if workspace_of(to)? != workspace {
            return Err(CoreError::OtherWorkspace);
        }
        if pane == to {
            return Ok(());
        }
        let mut list: Vec<(u32, PaneId, &Arc<Pane>)> = panes
            .iter()
            .filter_map(|(&id, found)| {
                let st = lock(&found.state);
                (st.info.workspace == workspace).then_some((st.info.order, id, found))
            })
            .collect();
        list.sort_by_key(|&(order, id, _)| (order, id));
        // The values are handed out again, so none passes a new pane's id.
        let orders: Vec<u32> = list.iter().map(|&(order, ..)| order).collect();
        let position = |id| {
            list.iter()
                .position(|&(_, other, _)| other == id)
                .ok_or(CoreError::NoSuchPane(id))
        };
        let (from, target) = (position(pane)?, position(to)?);
        let moved = list.remove(from);
        list.insert(target, moved);
        for ((.., found), order) in list.into_iter().zip(orders) {
            let mut st = lock(&found.state);
            if st.info.order != order {
                st.info.order = order;
                self.publish(&st);
            }
        }
        Ok(())
    }

    pub fn panes(&self) -> Vec<PaneInfo> {
        self.pane_list()
            .iter()
            .map(|p| lock(&p.state).info.clone())
            .collect()
    }

    pub fn snapshot(&self, pane: PaneId) -> Option<Snapshot> {
        let pane = self.pane(pane).ok()?;
        let st = lock(&pane.state);
        Some(st.snapshot())
    }

    /// The pane's screen as plain text, taken under the pane lock.
    pub fn capture(&self, pane: PaneId, scrollback: bool) -> Option<String> {
        let pane = self.pane(pane).ok()?;
        let st = lock(&pane.state);
        Some(st.capture(scrollback))
    }

    /// The last `max` rows of the pane's screen with colors, taken under the
    /// pane lock.
    pub fn styled_tail(&self, pane: PaneId, max: usize) -> Option<Vec<StyledLine>> {
        let pane = self.pane(pane).ok()?;
        let st = lock(&pane.state);
        Some(st.styled(max))
    }

    /// Sets the size for new and restored panes and resizes the listed panes.
    /// Each pane whose size changed emits a fresh snapshot; unlisted panes and
    /// unknown ids are left alone.
    pub fn resize(&self, default: Size, panes: &[PaneSize]) {
        *lock(&self.inner.size) = Size::clamped(default.rows, default.cols);
        for entry in panes {
            let Ok(pane) = self.pane(entry.pane) else {
                continue;
            };
            let size = Size::clamped(entry.size.rows, entry.size.cols);
            let mut st = lock(&pane.state);
            if st.emulator.size() == size {
                continue;
            }
            pane.resize_pty(size);
            st.emulator.resize(size);
            st.seq += 1;
            let _ = self.inner.events.send(EngineEvent::Snapshot(st.snapshot()));
        }
    }

    pub fn size(&self) -> Size {
        *lock(&self.inner.size)
    }

    /// Kills the pane's process (if running), removes the pane and cleans up
    /// its worktree. Returns a notice for the user if something was kept.
    pub fn close(&self, pane: PaneId) -> Result<Option<String>, CoreError> {
        let removed = self.remove(pane)?;
        let Some(wt) = &removed.worktree else {
            return Ok(None);
        };
        Ok(match worktree::cleanup(wt) {
            Cleanup::Removed => None,
            Cleanup::RemovedKeptBranch => Some(format!("kept branch {} (has commits)", wt.branch)),
            Cleanup::KeptDirty => Some(format!(
                "kept worktree {} (uncommitted changes)",
                wt.path.display()
            )),
        })
    }

    /// Kills and removes a pane, leaving any worktree on disk.
    fn remove(&self, pane: PaneId) -> Result<Arc<Pane>, CoreError> {
        let removed = lock(&self.inner.panes)
            .remove(&pane)
            .ok_or(CoreError::NoSuchPane(pane))?;
        removed.kill();
        let _ = self.inner.events.send(EngineEvent::PaneRemoved(pane));
        tracing::info!(%pane, "closed");
        Ok(removed)
    }

    /// Re-evaluates time-based agent state and follows where each shell is.
    /// Call periodically (e.g. 4×/s).
    pub fn tick(&self, now: Instant) {
        for pane in self.pane_list() {
            let mut st = lock(&pane.state);
            let mut changed = st.refresh(now);
            // Nothing more to read. If it is being read right now, the next
            // tick forgets it: this one must not wait.
            if st.info.state.is_exited()
                && let Ok(mut reader) = pane.usage.try_lock()
            {
                *reader = UsageReader::default();
            }
            if deliver(&pane, &mut st, now) {
                changed = Some(st.info.clone());
            }
            if changed.is_some() {
                self.publish(&st);
            }
        }
        self.refresh_folders();
    }

    /// Closes every pane. Worktrees are left in place.
    pub fn shutdown(&self) {
        let ids: Vec<PaneId> = lock(&self.inner.panes).keys().copied().collect();
        for id in ids {
            let _ = self.remove(id);
        }
    }

    fn publish(&self, st: &PaneState) {
        pane::publish(&self.inner.events, st);
    }

    fn pane(&self, id: PaneId) -> Result<Arc<Pane>, CoreError> {
        lock(&self.inner.panes)
            .get(&id)
            .cloned()
            .ok_or(CoreError::NoSuchPane(id))
    }

    fn pane_list(&self) -> Vec<Arc<Pane>> {
        lock(&self.inner.panes).values().cloned().collect()
    }
}

/// Whether `pane` is still the one registered under its id: not closed, and
/// not replaced by a restart.
fn is_current(panes: &BTreeMap<PaneId, Arc<Pane>>, pane: &Pane) -> bool {
    panes
        .get(&pane.id)
        .is_some_and(|p| std::ptr::eq(Arc::as_ptr(p), pane))
}
