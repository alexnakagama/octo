use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use octo_protocol::{
    Activity, ActivityKind, AgentState, BaseStatus, CatchUp, ENV_PANE_ID, ENV_SOCKET, GithubStatus,
    HookEvent, IssueSummary, PaneId, PaneInfo, PaneSize, PrFeedback, PrState, PullRequest,
    RepoInfo, Size, SpawnRequest, Subagent, SubagentOp, TodoItem, TodoOp, WorkspaceId,
    WorkspaceInfo,
};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use tokio::sync::broadcast;

use crate::agent::{AgentTracker, Heuristics};
use crate::catch_up;
use crate::claude_settings;
use crate::folder;
use crate::issue;
use crate::launch;
use crate::manifest::{SavedPane, SavedWorkspace, SavedWorktree};
use crate::overlap::{self, Work};
use crate::pace::{Refs, Stamp};
use crate::pane::{self, Pane, PaneParts, PaneState, progress};
use crate::pr;
use crate::profile::{self, AgentHooks, AgentProfile, PromptMode};
use crate::prompt::{self, Menu};
use crate::sync::lock;
use crate::term::Emulator;
use crate::term::StyledLine;
use crate::touch;
use crate::usage::UsageReader;
use crate::worktree::{self, Cleanup, Worktree, WorktreeError};

/// Largest diff handed out, well under the protocol's frame limit.
/// Longest activity text kept, in chars.
pub(crate) const MAX_ACTIVITY_CHARS: usize = 80;

/// Most todo items kept per pane.
const MAX_TODOS: usize = 100;

/// Most running sub-agents kept per pane.
const MAX_SUBAGENTS: usize = 16;

const MAX_DIFF_BYTES: usize = 4 * 1024 * 1024;

/// A resumed agent that fails sooner than this is started again from scratch.
const RESUME_GRACE: Duration = Duration::from_secs(2);

/// The identity a restarted pane takes over from the one it replaces.
struct Reuse {
    id: PaneId,
    /// The old pane's last sequence number, so that the new one counts on and
    /// clients don't drop its output as already seen.
    seq: u64,
    /// Clients send a size only when a tile changes, so it carries over.
    size: Size,
    /// The pane keeps its place in the list.
    order: u32,
}

/// Environment variables to set for a pane, as name and value.
type Env = Vec<(String, String)>;

/// How long a menu that was just answered is refused, so that a second tap
/// doesn't type into it before the agent has redrawn.
const CHOOSE_SETTLE: Duration = Duration::from_secs(1);

/// Whether a pane in `state` may be waiting at a menu. Answering one question
/// of several makes the pane idle, and no hook says that the next one is up.
fn may_show_menu(state: AgentState) -> bool {
    matches!(state, AgentState::Waiting | AgentState::Idle)
}

/// What answers a menu.
enum MenuAnswer<'a> {
    /// Esc.
    Cancel,
    /// The option numbered so.
    Choose(u8),
    /// Exactly the options numbered so, in a menu of checkboxes.
    Check(&'a [u8]),
}

/// The keys that tick exactly the options at `picks` of a menu of checkboxes
/// and confirm them, in one write. Claude Code takes a run of characters in one
/// write as text, so each tick is a Space with arrow keys between them, never
/// a digit.
fn check_keys(menu: &Menu, picks: &[usize]) -> Result<Vec<u8>, CoreError> {
    let Some(checks) = &menu.checks else {
        return Err(CoreError::Queue("not a menu of checkboxes"));
    };
    let mut keys = Vec::new();
    let mut cursor = menu.selected;
    let mut move_to = |keys: &mut Vec<u8>, to: usize| {
        let arrow: &[u8] = if to > cursor { b"\x1b[B" } else { b"\x1b[A" };
        keys.extend(arrow.repeat(to.abs_diff(cursor)));
        cursor = to;
    };
    for (at, option) in menu.options.iter().enumerate() {
        let want = picks.contains(&at);
        if want == checks.checked.get(at).copied().unwrap_or(false) {
            continue;
        }
        // Ticking it would open a text field instead.
        if want && prompt::asks_for_text(&option.label) {
            return Err(CoreError::Queue("that option needs typing at the computer"));
        }
        move_to(&mut keys, at);
        keys.push(b' ');
    }
    // The confirming row comes after the last option.
    move_to(&mut keys, menu.options.len());
    keys.push(b'\r');
    Ok(keys)
}

/// The keys that pick option `at` of `menu`: its digit, or for a menu without
/// numbers the arrow keys from the cursor to it, then Enter, in one write.
fn menu_keys(menu: &Menu, at: usize) -> Result<Vec<u8>, CoreError> {
    if menu.numbered {
        return match menu.options[at].n {
            n @ 1..=9 => Ok(vec![b'0' + n]),
            _ => Err(CoreError::Queue("option out of reach")),
        };
    }
    let arrow: &[u8] = if at > menu.selected {
        b"\x1b[B"
    } else {
        b"\x1b[A"
    };
    let mut keys = arrow.repeat(at.abs_diff(menu.selected));
    keys.push(b'\r');
    Ok(keys)
}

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

    /// The workspaces, in the user's order.
    pub fn workspaces(&self) -> Vec<WorkspaceInfo> {
        Self::in_order(&lock(&self.inner.workspaces))
    }

    fn in_order(workspaces: &BTreeMap<WorkspaceId, WorkspaceInfo>) -> Vec<WorkspaceInfo> {
        let mut list: Vec<WorkspaceInfo> = workspaces.values().cloned().collect();
        list.sort_by_key(|w| (w.order, w.id));
        list
    }

    /// Creates a workspace; the name defaults to its id, until a pane gives it
    /// a project's.
    pub fn create_workspace(&self, name: Option<String>, cwd: Option<String>) -> WorkspaceId {
        let mut workspaces = lock(&self.inner.workspaces);
        let id = WorkspaceId(self.inner.next_workspace.fetch_add(1, Ordering::SeqCst));
        let name = name.filter(|n| !n.is_empty());
        if name.is_none() {
            lock(&self.inner.auto_named).insert(id);
        }
        let info = WorkspaceInfo {
            id,
            name: name.unwrap_or_else(|| id.to_string()),
            cwd,
            order: id.0,
        };
        workspaces.insert(id, info.clone());
        let _ = self.inner.events.send(EngineEvent::WorkspaceAdded(info));
        id
    }

    pub fn rename_workspace(&self, id: WorkspaceId, name: String) -> Result<(), CoreError> {
        let mut workspaces = lock(&self.inner.workspaces);
        let ws = workspaces
            .get_mut(&id)
            .ok_or(CoreError::NoSuchWorkspace(id))?;
        if ws.name != name {
            lock(&self.inner.auto_named).remove(&id);
        }
        ws.name = name;
        let _ = self
            .inner
            .events
            .send(EngineEvent::WorkspaceUpdated(ws.clone()));
        Ok(())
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

    /// Moves workspace `id` to the place of `to`; those in between shift by
    /// one.
    pub fn move_workspace(&self, id: WorkspaceId, to: WorkspaceId) -> Result<(), CoreError> {
        // Held throughout, so that the order changes as one.
        let mut workspaces = lock(&self.inner.workspaces);
        let mut list = Self::in_order(&workspaces);
        let position = |id| {
            list.iter()
                .position(|w| w.id == id)
                .ok_or(CoreError::NoSuchWorkspace(id))
        };
        let (from, target) = (position(id)?, position(to)?);
        if from == target {
            return Ok(());
        }
        // The values are handed out again, so none passes a new workspace's id.
        let orders: Vec<u32> = list.iter().map(|w| w.order).collect();
        let moved = list.remove(from);
        list.insert(target, moved);
        for (info, order) in list.into_iter().zip(orders) {
            if let Some(ws) = workspaces.get_mut(&info.id)
                && ws.order != order
            {
                ws.order = order;
                let _ = self
                    .inner
                    .events
                    .send(EngineEvent::WorkspaceUpdated(ws.clone()));
            }
        }
        Ok(())
    }

    /// Closes the workspace and every pane in it. The last workspace stays.
    pub fn close_workspace(&self, id: WorkspaceId) -> Result<(), CoreError> {
        let mut workspaces = lock(&self.inner.workspaces);
        if !workspaces.contains_key(&id) {
            return Err(CoreError::NoSuchWorkspace(id));
        }
        if workspaces.len() == 1 {
            return Err(CoreError::LastWorkspace);
        }
        workspaces.remove(&id);
        lock(&self.inner.auto_named).remove(&id);
        let _ = self.inner.events.send(EngineEvent::WorkspaceRemoved(id));
        let doomed: Vec<PaneId> = self
            .panes()
            .into_iter()
            .filter(|p| p.workspace == id)
            .map(|p| p.id)
            .collect();
        drop(workspaces);
        for pane in doomed {
            if let Err(e) = self.close(pane) {
                tracing::warn!(%pane, "closing workspace pane: {e}");
            }
        }
        Ok(())
    }

    /// Names workspace `id` after the project `dir` is in, if octo still may.
    /// With `only_numbered`, a name taken from an earlier project stays. Must
    /// not be called with `panes` or a pane's state locked.
    fn name_workspace(&self, id: WorkspaceId, dir: &Path, only_numbered: bool) {
        // Read before locking: the filesystem can hang.
        let project = folder::project(dir);
        let Some(base) = project.as_deref().and_then(Path::file_name) else {
            return;
        };
        let base = base.to_string_lossy();
        let mut workspaces = lock(&self.inner.workspaces);
        if !lock(&self.inner.auto_named).contains(&id) {
            return;
        }
        let taken = |name: &str| workspaces.values().any(|w| w.id != id && w.name == name);
        let mut name = base.to_string();
        let mut n = 1u32;
        while taken(&name) {
            n += 1;
            name = format!("{base}-{n}");
        }
        let Some(ws) = workspaces.get_mut(&id) else {
            return;
        };
        if ws.name == name || (only_numbered && ws.name != id.to_string()) {
            return;
        }
        ws.name = name;
        let _ = self
            .inner
            .events
            .send(EngineEvent::WorkspaceUpdated(ws.clone()));
    }

    /// The workspace a request targets and the cwd it resolves to: the
    /// request's own, then the workspace's.
    fn resolve_workspace(
        workspaces: &MutexGuard<'_, BTreeMap<WorkspaceId, WorkspaceInfo>>,
        req: &SpawnRequest,
    ) -> Result<(WorkspaceId, Option<String>), CoreError> {
        let ws = match req.workspace {
            Some(id) => workspaces.get(&id).ok_or(CoreError::NoSuchWorkspace(id))?,
            None => workspaces
                .values()
                .min_by_key(|w| (w.order, w.id))
                .ok_or(CoreError::NoSuchWorkspace(WorkspaceId(1)))?,
        };
        Ok((ws.id, req.cwd.clone().or_else(|| ws.cwd.clone())))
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
    fn with_issue(&self, req: SpawnRequest, number: u64) -> Result<SpawnRequest, CoreError> {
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

    pub fn spawn(&self, req: SpawnRequest) -> Result<PaneId, CoreError> {
        let req = match req.issue {
            Some(number) => self.with_issue(req, number)?,
            None => req,
        };
        let config = &self.inner.config;
        let Resolved {
            command,
            env,
            typed,
        } = resolve_command(&req, &config.profiles, config.agent_hooks.as_deref())?;
        let name = req.name.clone().unwrap_or_else(|| req.profile.clone());

        let (workspace, cwd) = Self::resolve_workspace(&lock(&self.inner.workspaces), &req)?;
        // The PTY library would silently start in the home directory instead.
        if let Some(cwd) = &cwd
            && !Path::new(cwd).is_dir()
        {
            return Err(CoreError::NoSuchFolder(cwd.clone()));
        }
        let req = SpawnRequest {
            cwd,
            workspace: Some(workspace),
            ..req
        };

        let worktree = if req.worktree {
            let cwd = match &req.cwd {
                Some(cwd) => PathBuf::from(cwd),
                None => std::env::current_dir()?,
            };
            // Git can take long, so the workspaces aren't locked meanwhile.
            let _creating = lock(&self.inner.creating);
            let wt =
                worktree::create(&cwd, &name).map_err(|e| CoreError::Worktree(e.to_string()))?;
            Some(wt)
        } else {
            None
        };

        let result = self.start_pane(&req, command, env, name, worktree.clone(), None, None);
        if result.is_ok()
            && let Some(cwd) = &req.cwd
        {
            self.name_workspace(workspace, Path::new(cwd), true);
        }
        match (&result, typed) {
            (Ok(id), Some(typed)) => self.write(*id, typed)?,
            (Err(_), _) => {
                if let Some(wt) = &worktree {
                    worktree::cleanup(wt);
                }
            }
            _ => {}
        }
        result
    }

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

    /// Starts `command` on a new PTY, inside `worktree` if there is one.
    /// `restoring` is the saved pane this one brings back, if any. The pane
    /// gets a new id unless `reuse` gives it one. `req` has to name a workspace.
    /// Must not be called with the workspaces locked.
    #[allow(clippy::too_many_arguments)]
    fn start_pane(
        &self,
        req: &SpawnRequest,
        command: Vec<String>,
        env: Env,
        name: String,
        worktree: Option<Worktree>,
        restoring: Option<&SavedPane>,
        reuse: Option<Reuse>,
    ) -> Result<PaneId, CoreError> {
        let (program, args) = command.split_first().ok_or(CoreError::EmptyCommand)?;
        let workspace = req
            .workspace
            .ok_or(CoreError::NoSuchWorkspace(WorkspaceId(0)))?;
        // Held until the pane is registered, so the workspace can't vanish. It
        // may have since the caller resolved it.
        let workspaces = lock(&self.inner.workspaces);
        if !workspaces.contains_key(&workspace) {
            return Err(CoreError::NoSuchWorkspace(workspace));
        }
        let cwd = match &worktree {
            Some(wt) => Some(wt.path.to_string_lossy().into_owned()),
            None => req.cwd.clone(),
        };

        let (id, seq, size, order) = match reuse {
            Some(reuse) => (reuse.id, reuse.seq + 1, reuse.size, reuse.order),
            None => {
                let id = PaneId(self.inner.next_id.fetch_add(1, Ordering::SeqCst));
                (id, 0, *lock(&self.inner.size), id.0)
            }
        };

        let pty = native_pty_system()
            .openpty(PtySize {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| CoreError::Pty(e.to_string()))?;

        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        if let Some(cwd) = &cwd {
            cmd.cwd(cwd);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env(ENV_PANE_ID, id.to_string());
        if let Some(socket) = &self.inner.config.socket_path {
            cmd.env(ENV_SOCKET, socket);
        }
        // The request comes last, so it wins over the profile.
        for (k, v) in env.iter().chain(&req.env) {
            cmd.env(k, v);
        }

        let child = pty
            .slave
            .spawn_command(cmd)
            .map_err(|e| CoreError::Pty(format!("failed to start `{program}`: {e}")))?;
        // Drop our copy of the slave so reads see EOF when the child exits.
        drop(pty.slave);
        let reader = pty
            .master
            .try_clone_reader()
            .map_err(|e| CoreError::Pty(e.to_string()))?;
        let writer = pty
            .master
            .take_writer()
            .map_err(|e| CoreError::Pty(e.to_string()))?;

        let config = &self.inner.config;
        let scan_prompts = runs_codex(&config.profiles, req, &command);
        let turn_end_only = reports_only_turn_ends(
            &config.profiles,
            req,
            &command,
            config.agent_hooks.is_some(),
        );
        let spawned_at = octo_protocol::now_ms();
        let info = PaneInfo {
            id,
            workspace,
            name,
            profile: req.profile.clone(),
            command: command.clone(),
            cwd,
            state: AgentState::Starting,
            title: None,
            branch: worktree.as_ref().map(|wt| wt.branch.clone()),
            changes: None,
            base: None,
            overlaps: Vec::new(),
            pr: restoring.and_then(|saved| saved.pr.clone()),
            pr_status: None,
            restored: restoring.is_some(),
            state_since: spawned_at,
            spawned_at,
            activity: None,
            todos: None,
            subagents: Vec::new(),
            queued: Vec::new(),
            usage: None,
            touched: Vec::new(),
            changed_files: Vec::new(),
            issue: req
                .issue
                .or_else(|| restoring.and_then(|saved| saved.issue)),
            order,
            pinned: restoring.is_some_and(|saved| saved.pinned),
        };
        let state = PaneState {
            emulator: Emulator::new(size),
            seq,
            // A custom command may be an agent, whatever its profile says.
            tracker: if req.profile == "shell" && req.command.is_empty() {
                AgentTracker::for_shell(self.inner.config.heuristics)
            } else if turn_end_only {
                AgentTracker::for_turn_end_hooks(self.inner.config.heuristics)
            } else {
                AgentTracker::new(self.inner.config.heuristics)
            },
            info: info.clone(),
            pr_generation: 0,
            profile: req.profile.clone(),
            requested_command: req.command.clone(),
            // Kept until the agent reports again, in case we restart first.
            agent_session: restoring.and_then(|saved| saved.agent_session.clone()),
            changed_files: Arc::default(),
            todos: Vec::new(),
            transcript: None,
            queue: Default::default(),
            enter_at: None,
            awaiting_turn: false,
            turn_deadline: None,
            screen_prompt: None,
            scan_prompts,
            unscanned: false,
            scanned_at: None,
            chosen: None,
        };

        // Register and announce before the reader starts, so PaneAdded
        // always precedes the pane's first Output.
        let mut panes = lock(&self.inner.panes);
        let _ = self.inner.events.send(EngineEvent::PaneAdded(info));
        let pane = Pane::start(
            PaneParts {
                state,
                master: pty.master,
                child,
                reader,
                writer,
                worktree,
            },
            self.inner.events.clone(),
        )?;
        panes.insert(id, pane);
        drop(panes);
        drop(workspaces);

        tracing::info!(pane = %id, ?command, "spawned");
        Ok(id)
    }

    /// Sends user input to a pane.
    pub fn write(&self, pane: PaneId, data: Vec<u8>) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        pane.send_input(data);
        let st = lock(&pane.state);
        self.after_input(st);
        Ok(())
    }

    /// Sends mouse input that answers nothing, so the pane's state stays.
    pub fn pointer(&self, pane: PaneId, data: Vec<u8>) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        lock(&pane.state).tracker.on_pointer(Instant::now());
        pane.send_input(data);
        Ok(())
    }

    /// The user looked at the pane: an agent that only finished its turn no
    /// longer waits. One that asks something still does.
    pub fn seen(&self, pane: PaneId) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let st = lock(&pane.state);
        let turn_done = st
            .info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::TurnDone);
        if st.info.state == AgentState::Waiting
            && turn_done
            && prompt::menu(&st.emulator.text(false)).is_none()
        {
            self.after_input(st);
        }
        Ok(())
    }

    /// Presses `key` (`1`, `2`, `3` or Esc) at the permission prompt that
    /// appeared at `since`, and sends nothing if the pane has moved on.
    pub fn answer_prompt(&self, pane: PaneId, since: u64, key: u8) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        if !matches!(key, b'1'..=b'3' | 0x1b) {
            return Err(CoreError::Queue("not an answer to a prompt"));
        }
        // Checked and sent under one lock, so a hook can't slip in between.
        let st = lock(&pane.state);
        if st.info.state_since != since {
            return Err(CoreError::Stale);
        }
        let permission = st
            .info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::Permission);
        if st.info.state != AgentState::Waiting || !permission {
            return Err(CoreError::Queue("there is no permission prompt"));
        }
        pane.send_input(vec![key]);
        self.after_input(st);
        Ok(())
    }

    /// Presses Esc to stop the turn an agent has been working on since `since`,
    /// and sends nothing if the pane has moved on or isn't working.
    pub fn interrupt(&self, pane: PaneId, since: u64) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        // Checked and sent under one lock, so a hook can't slip in between.
        let st = lock(&pane.state);
        if st.info.state_since != since {
            return Err(CoreError::Stale);
        }
        if st.tracker.is_shell() {
            return Err(CoreError::Queue("a shell has no turns"));
        }
        if st.info.state != AgentState::Working {
            return Err(CoreError::Queue("it is not working"));
        }
        pane.send_input(vec![0x1b]);
        self.after_input(st);
        Ok(())
    }

    /// The selection menu the pane is waiting at, read from its screen under
    /// the pane lock.
    pub fn menu(&self, pane: PaneId) -> Option<Menu> {
        let pane = self.pane(pane).ok()?;
        let st = lock(&pane.state);
        if !may_show_menu(st.info.state) {
            return None;
        }
        prompt::menu(&st.emulator.text(false))
    }

    /// Picks option `n` of the menu `menu`, or cancels it with Esc for `None`,
    /// and sends nothing if the pane no longer shows that menu.
    pub fn choose(&self, pane: PaneId, menu: &str, n: Option<u8>) -> Result<(), CoreError> {
        let answer = n.map_or(MenuAnswer::Cancel, MenuAnswer::Choose);
        self.answer_menu(pane, None, menu, answer)
    }

    /// Ticks exactly the options numbered in `picks` of the menu of checkboxes
    /// `menu`, then confirms them, and sends nothing if the pane no longer shows it.
    pub fn check(&self, pane: PaneId, menu: &str, picks: &[u8]) -> Result<(), CoreError> {
        self.answer_menu(pane, None, menu, MenuAnswer::Check(picks))
    }

    /// Like [`Engine::choose`], but only in the wait that began at `since`: the
    /// same options asked again later have the same id.
    pub fn choose_in_wait(
        &self,
        pane: PaneId,
        since: u64,
        menu: &str,
        n: u8,
    ) -> Result<(), CoreError> {
        self.answer_menu(pane, Some(since), menu, MenuAnswer::Choose(n))
    }

    fn answer_menu(
        &self,
        pane: PaneId,
        since: Option<u64>,
        menu: &str,
        answer: MenuAnswer<'_>,
    ) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        // Checked and sent under one lock, so output or a hook can't slip in between.
        let mut st = lock(&pane.state);
        if since.is_some_and(|since| st.info.state_since != since) {
            return Err(CoreError::Stale);
        }
        let answered = st
            .chosen
            .as_ref()
            .is_some_and(|(id, at)| id == menu && at.elapsed() < CHOOSE_SETTLE);
        let shown = (may_show_menu(st.info.state) && !answered)
            .then(|| prompt::menu(&st.emulator.text(false)))
            .flatten()
            .filter(|m| m.id == menu)
            .ok_or(CoreError::Stale)?;
        let at = |n: u8| {
            shown
                .options
                .iter()
                .position(|o| o.n == n)
                .ok_or(CoreError::Queue("no such option"))
        };
        let keys = match answer {
            MenuAnswer::Cancel => vec![0x1b],
            MenuAnswer::Choose(_) if shown.checks.is_some() => {
                return Err(CoreError::Queue("pick the options, then confirm"));
            }
            MenuAnswer::Choose(n) => menu_keys(&shown, at(n)?)?,
            MenuAnswer::Check(picks) => {
                let picks = picks
                    .iter()
                    .map(|&n| at(n))
                    .collect::<Result<Vec<_>, _>>()?;
                check_keys(&shown, &picks)?
            }
        };
        pane.send_input(keys);
        st.chosen = Some((shown.id, Instant::now()));
        self.after_input(st);
        Ok(())
    }

    /// Updates the pane's state after input was sent to it.
    fn after_input(&self, mut st: MutexGuard<'_, PaneState>) {
        let now = Instant::now();
        // The key that answers a permission prompt hides it from us; don't
        // let the queue type into what may still be on screen.
        if st
            .info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::Permission)
        {
            st.awaiting_turn = true;
            st.turn_deadline = None;
        }
        st.tracker.on_input(now);
        let changed = st.refresh(now);
        if changed.is_some() {
            self.publish(&st);
        }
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

    /// Closes a pane and deletes its worktree and branch, **including any work
    /// in them**. Returns a notice.
    pub fn discard(&self, pane: PaneId) -> Result<String, CoreError> {
        let target = self.pane(pane)?;
        let wt = worktree_of(&target)?;
        self.remove(pane)?;
        worktree::discard(wt).map_err(|e| CoreError::Worktree(e.to_string()))?;
        Ok(format!("discarded {}", wt.branch))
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

    /// Re-measures the changes of every worktree that may have new ones and
    /// where it stands against its base branch, then which of them change the
    /// same files. A worktree without a sign of work is measured only now and
    /// then. Runs git, so it blocks.
    pub fn refresh_changes(&self) {
        self.refresh_changes_at(Instant::now());
    }

    fn refresh_changes_at(&self, now: Instant) {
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
    fn measure(&self, pane: &Pane, now: Instant) {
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

    /// A state report from the agent's hooks. `session` is its conversation
    /// id, if the report carried one. `activity` replaces the current one, so
    /// `None` clears it; a state change clears it first. An approval dialog
    /// found on the screen outlasts a report without one.
    pub fn hook(
        &self,
        pane: PaneId,
        event: HookEvent,
        session: Option<String>,
        activity: Option<Activity>,
    ) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let mut st = lock(&pane.state);
        let news = st.tracker.on_hook(event);
        let mut changed = st.refresh(Instant::now());
        let new_session = session.is_some() && st.agent_session != session;
        if new_session {
            st.agent_session = session;
            st.transcript = None;
            // Another conversation has another todo list, sub-agents and usage.
            st.todos.clear();
            st.info.todos = None;
            st.info.usage = None;
            st.info.subagents.clear();
            changed = Some(st.info.clone());
        }
        let activity = activity
            .map(|a| Activity {
                text: a.text.chars().take(MAX_ACTIVITY_CHARS).collect(),
                ..a
            })
            .or_else(|| st.screen_prompt.clone());
        if news && st.info.activity != activity {
            st.info.activity = activity;
            changed = Some(st.info.clone());
        }
        if deliver(&pane, &mut st, Instant::now()) {
            changed = Some(st.info.clone());
        }
        if changed.is_some() {
            self.publish(&st);
        }
        drop(st);
        if new_session {
            lock(&pane.usage).restart();
        }
        Ok(())
    }

    /// Reads what the agent has added to its transcript at `path`, as named
    /// by its hooks, and publishes the pane's token usage if that changed.
    pub fn transcript(&self, pane: PaneId, path: &Path) -> Result<(), CoreError> {
        let target = self.pane(pane)?;
        let mut reader = lock(&target.usage);
        {
            let mut st = lock(&target.state);
            // Kept for `catch_up`, which also reads after the agent exits.
            st.transcript = Some(path.to_owned());
            if st.info.state.is_exited() {
                *reader = UsageReader::default();
                return Ok(());
            }
        }
        // The read happens without the pane lock (ADR 0002).
        let Some(usage) = reader.poll(path)? else {
            return Ok(());
        };
        let mut st = lock(&target.state);
        if st.info.state.is_exited() || st.info.usage.as_ref() == Some(&usage) {
            return Ok(());
        }
        st.info.usage = Some(usage);
        self.publish(&st);
        Ok(())
    }

    /// What the pane's agent did since its latest prompt, read from the
    /// transcript its hooks named.
    pub fn catch_up(&self, pane: PaneId) -> Result<CatchUp, CoreError> {
        let pane = self.pane(pane)?;
        let (path, cwd) = {
            let st = lock(&pane.state);
            (st.transcript.clone(), st.info.cwd.clone())
        };
        // Reads the filesystem, so not under the lock.
        let mut catch_up = catch_up::read(&path.ok_or(CoreError::NoConversation)?)?;
        let worktree = pane.worktree.as_ref().map(|wt| wt.path.as_path());
        let roots: Vec<&Path> = worktree
            .into_iter()
            .chain(cwd.as_deref().map(Path::new))
            .collect();
        for file in &mut catch_up.files {
            *file = touch::relative(file, &roots);
        }
        Ok(catch_up)
    }

    /// The agent's context window, as Claude Code reported it to
    /// `octo statusline` (ADR 0069, 0070). A size replaces the window guessed
    /// from the model, now and for the rest of the agent's run; the
    /// percentage replaces the one computed from the tokens.
    pub fn context_window(
        &self,
        pane: PaneId,
        window: Option<u64>,
        used: Option<u8>,
    ) -> Result<(), CoreError> {
        let target = self.pane(pane)?;
        // Held until the usage is published, so an older one can't follow.
        let mut reader = lock(&target.usage);
        if lock(&target.state).info.state.is_exited() {
            return Ok(());
        }
        let Some(usage) = reader.set_reported(window, used) else {
            return Ok(());
        };
        let mut st = lock(&target.state);
        if st.info.state.is_exited() || st.info.usage.as_ref() == Some(&usage) {
            return Ok(());
        }
        st.info.usage = Some(usage);
        self.publish(&st);
        Ok(())
    }

    /// Holds `text` until the agent's turn ends, then submits it. An agent
    /// that is already waiting for input gets it at once.
    pub fn queue(&self, pane: PaneId, text: String) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        if text.trim().is_empty() {
            return Err(CoreError::Queue("it is empty"));
        }
        let mut st = lock(&pane.state);
        if st.tracker.is_shell() {
            return Err(CoreError::Queue("a shell has no turns"));
        }
        if matches!(st.info.state, AgentState::Exited { .. }) {
            return Err(CoreError::Queue("the program has exited"));
        }
        st.queue.push_back(text);
        st.info.queued = st.queue.iter().cloned().collect();
        deliver(&pane, &mut st, Instant::now());
        self.publish(&st);
        Ok(())
    }

    /// Drops the prompts that haven't been delivered.
    pub fn clear_queue(&self, pane: PaneId) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let mut st = lock(&pane.state);
        // Also a way out of the hold after a permission prompt.
        st.awaiting_turn = false;
        st.turn_deadline = None;
        if st.queue.is_empty() {
            return Ok(());
        }
        st.queue.clear();
        st.info.queued.clear();
        self.publish(&st);
        Ok(())
    }

    /// A change to the agent's running sub-agents, as reported by its hooks.
    /// Changes to sub-agents it doesn't have are ignored.
    pub fn subagent(&self, pane: PaneId, op: SubagentOp) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let mut st = lock(&pane.state);
        if !apply_subagent(&mut st.info.subagents, op) {
            return Ok(());
        }
        self.publish(&st);
        Ok(())
    }

    /// A change to the agent's todo list, as reported by its hooks. Changes
    /// to items it doesn't have are ignored.
    pub fn todo(&self, pane: PaneId, op: TodoOp) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let mut st = lock(&pane.state);
        apply_todo(&mut st.todos, op);
        let todos = progress(&st.todos);
        if st.info.todos == todos {
            return Ok(());
        }
        st.info.todos = todos;
        self.publish(&st);
        Ok(())
    }

    /// A file the agent is changing, as reported by its hooks.
    pub fn touch(&self, pane: PaneId, path: &str) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let cwd = lock(&pane.state).info.cwd.clone();
        let worktree = pane.worktree.as_ref().map(|wt| wt.path.as_path());
        let roots: Vec<&Path> = worktree
            .into_iter()
            .chain(cwd.as_deref().map(Path::new))
            .collect();
        // Reads the filesystem, so not under the lock.
        let path = touch::relative(path, &roots);
        let mut st = lock(&pane.state);
        touch::record(&mut st.info.touched, path, octo_protocol::now_ms());
        self.publish(&st);
        Ok(())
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

    /// Sets `cwd` of every running shell to the folder it is in now. Agents
    /// keep the folder they were started in.
    fn refresh_folders(&self) {
        for pane in self.pane_list() {
            let Some(pid) = pane.pid else {
                continue;
            };
            let last = {
                let st = lock(&pane.state);
                let followed = st.profile == "shell"
                    && st.requested_command.is_empty()
                    && !matches!(st.info.state, AgentState::Exited { .. });
                if !followed {
                    continue;
                }
                st.info.cwd.clone()
            };
            // No lock is held while the filesystem is read.
            let Some(dir) = folder::live(pid) else {
                continue;
            };
            let Some(cwd) = dir.to_str() else {
                continue;
            };
            // A deleted folder isn't a directory: the last good one stays.
            if last.as_deref() == Some(cwd) || !dir.is_dir() {
                continue;
            }
            // Holding the map keeps this update ahead of any `PaneRemoved`.
            let panes = lock(&self.inner.panes);
            if !is_current(&panes, &pane) {
                continue;
            }
            let mut st = lock(&pane.state);
            st.info.cwd = Some(cwd.to_string());
            let workspace = st.info.workspace;
            self.publish(&st);
            drop(st);
            drop(panes);
            self.name_workspace(workspace, &dir, false);
        }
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

/// Whether `pane` is still the one registered under its id: not closed, and
/// not replaced by a restart.
fn is_current(panes: &BTreeMap<PaneId, Arc<Pane>>, pane: &Pane) -> bool {
    panes
        .get(&pane.id)
        .is_some_and(|p| std::ptr::eq(Arc::as_ptr(p), pane))
}

/// What a spawn request runs.
struct Resolved {
    command: Vec<String>,
    env: Env,
    /// The initial prompt plus Enter, to write to the PTY after start.
    typed: Option<Vec<u8>>,
}

/// The command a spawn request runs and the profile's env. The command is the
/// request's own if it has one, otherwise the profile's, with state hooks added
/// when `agent_hooks` is set. The initial prompt goes on the command line if the
/// profile says so, and is otherwise returned to be typed.
fn resolve_command(
    req: &SpawnRequest,
    profiles: &[AgentProfile],
    agent_hooks: Option<&Path>,
) -> Result<Resolved, CoreError> {
    let profile = profile::resolve(profiles, &req.profile);
    let prompt = req.prompt.as_deref().filter(|p| !p.is_empty());
    let typed_prompt = |p: &str| format!("{p}\r").into_bytes();
    let (command, env, typed) = if req.command.is_empty() {
        let profile = profile.ok_or_else(|| CoreError::UnknownProfile(req.profile.clone()))?;
        let mut command = profile.command;
        if let Some(octo) = agent_hooks {
            let user_line = (profile.hooks == AgentHooks::Claude)
                .then(claude_settings::user_status_line)
                .flatten();
            command.extend(profile::hook_args(profile.hooks, octo, user_line.as_ref()));
        }
        let mut typed = None;
        if let Some(prompt) = prompt {
            match profile.prompt {
                PromptMode::Argument => {
                    command.extend(profile::prompt_args(profile.prompt, prompt));
                }
                PromptMode::Typed => typed = Some(typed_prompt(prompt)),
            }
        }
        (command, profile.env, typed)
    } else {
        // A custom command doesn't need a known profile, but gets its env.
        (
            req.command.clone(),
            profile.map(|p| p.env).unwrap_or_default(),
            prompt.map(typed_prompt),
        )
    };
    if command.is_empty() {
        return Err(CoreError::EmptyCommand);
    }
    Ok(Resolved {
        command,
        env,
        typed,
    })
}

/// The arguments that make `command` take up the saved conversation. Empty if
/// there is none to resume.
fn resume_command(saved: &SavedPane, profiles: &[AgentProfile], command: &[String]) -> Vec<String> {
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

/// Whether all the pane will hear from its agent is that a turn ended: Codex
/// without the hooks, which go on a profile's own command when `agent_hooks`
/// is set. A `codex` run by hand may have `notify` set up, so it counts too.
fn reports_only_turn_ends(
    profiles: &[AgentProfile],
    req: &SpawnRequest,
    command: &[String],
    agent_hooks: bool,
) -> bool {
    let hooked = agent_hooks
        && req.command.is_empty()
        && profile::resolve(profiles, &req.profile)
            .is_some_and(|p| p.hooks == profile::AgentHooks::Codex);
    !hooked && runs_codex(profiles, req, command)
}

/// Whether the pane runs Codex.
fn runs_codex(profiles: &[AgentProfile], req: &SpawnRequest, command: &[String]) -> bool {
    program_name(command).is_some_and(|name| name == "codex")
        || (req.command.is_empty()
            && profile::resolve(profiles, &req.profile)
                .is_some_and(|p| p.hooks == profile::AgentHooks::Codex))
}

fn program_name(command: &[String]) -> Option<&std::ffi::OsStr> {
    Path::new(command.first()?).file_name()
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

/// Marks a pane as having a pull request on its way until dropped.
struct Publishing<'a> {
    panes: &'a Mutex<BTreeSet<PaneId>>,
    pane: PaneId,
}

impl<'a> Publishing<'a> {
    /// `None` if the pane already has one on its way.
    fn start(panes: &'a Mutex<BTreeSet<PaneId>>, pane: PaneId) -> Option<Self> {
        // Not `then_some`: a guard made and dropped would unmark the other one.
        lock(panes).insert(pane).then(|| Publishing { panes, pane })
    }
}

impl Drop for Publishing<'_> {
    fn drop(&mut self) {
        lock(self.panes).remove(&self.pane);
    }
}

/// Refuses to commit under an agent that could be editing the files, or in a
/// pane that has exited.
fn refuse_busy(state: AgentState) -> Result<(), CoreError> {
    let reason = match state {
        AgentState::Working => "the agent is working",
        AgentState::Exited { .. } => "the pane has exited",
        _ => return Ok(()),
    };
    Err(CoreError::Worktree(reason.to_string()))
}

fn worktree_of(pane: &Pane) -> Result<&Worktree, CoreError> {
    pane.worktree
        .as_ref()
        .ok_or_else(|| CoreError::Worktree("pane has no worktree".to_string()))
}

fn pr_of(pane: &Pane) -> Result<PullRequest, CoreError> {
    lock(&pane.state)
        .info
        .pr
        .clone()
        .ok_or_else(|| CoreError::Worktree("pane has no pull request".to_string()))
}

fn worktree_error(e: WorktreeError) -> CoreError {
    match e {
        WorktreeError::Conflict(files) => CoreError::Conflict { files },
        e => CoreError::Worktree(e.to_string()),
    }
}

/// `cwd`, or else the daemon's own folder.
fn existing_dir(cwd: Option<&str>) -> Result<PathBuf, CoreError> {
    match cwd {
        Some(cwd) if !Path::new(cwd).is_dir() => Err(CoreError::NoSuchFolder(cwd.to_string())),
        Some(cwd) => Ok(PathBuf::from(cwd)),
        None => Ok(std::env::current_dir()?),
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

/// Applies `op` and says whether the list changed.
fn apply_subagent(subs: &mut Vec<Subagent>, op: SubagentOp) -> bool {
    let cut = |text: String| text.chars().take(MAX_ACTIVITY_CHARS).collect::<String>();
    let before = subs.len();
    match op {
        SubagentOp::Start { id, kind, text } => {
            let new = Subagent {
                id,
                kind: cut(kind),
                text: cut(text),
                since: octo_protocol::now_ms(),
            };
            if let Some(old) = subs.iter_mut().find(|old| old.id == new.id) {
                let changed = old.kind != new.kind || old.text != new.text;
                if changed {
                    *old = new;
                }
                return changed;
            }
            if before < MAX_SUBAGENTS {
                subs.push(new);
            }
        }
        SubagentOp::Rename { id, to } => {
            return match subs.iter_mut().find(|sub| sub.id == id) {
                Some(sub) if id != to => {
                    sub.id = to;
                    true
                }
                _ => false,
            };
        }
        SubagentOp::Stop { id } => subs.retain(|sub| sub.id != id),
        SubagentOp::Retain { ids } => subs.retain(|sub| ids.contains(&sub.id)),
    }
    subs.len() != before
}

fn apply_todo(todos: &mut Vec<TodoItem>, op: TodoOp) {
    let cut = |text: String| text.chars().take(MAX_ACTIVITY_CHARS).collect::<String>();
    let capped = |item: TodoItem| TodoItem {
        text: cut(item.text),
        ..item
    };
    match op {
        TodoOp::Replace(items) => {
            *todos = items.into_iter().take(MAX_TODOS).map(capped).collect();
        }
        TodoOp::Add(item) => {
            let item = capped(item);
            if let Some(old) = todos.iter_mut().find(|old| old.id == item.id) {
                *old = item;
            } else if todos.len() < MAX_TODOS {
                todos.push(item);
            }
        }
        TodoOp::Update { id, status, text } => {
            if let Some(item) = todos.iter_mut().find(|item| item.id == id) {
                item.status = status.unwrap_or(item.status);
                if let Some(text) = text {
                    item.text = cut(text);
                }
            }
        }
        TodoOp::Remove { id } => todos.retain(|item| item.id != id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use octo_protocol::{ActivityKind, Overlap, PrChecks, PrStatus, TodoProgress, TodoStatus};

    fn sh(script: &str) -> SpawnRequest {
        SpawnRequest {
            command: vec!["sh".into(), "-c".into(), script.into()],
            ..SpawnRequest::profile("test")
        }
    }

    fn resolve_builtin(req: &SpawnRequest, agent_hooks: Option<&Path>) -> Vec<String> {
        resolve_command(req, &profile::builtin(), agent_hooks)
            .unwrap()
            .command
    }

    #[test]
    fn configured_profile_is_listed_and_spawns_with_its_env() {
        let custom = AgentProfile {
            name: "custom".into(),
            command: vec![
                "sh".into(),
                "-c".into(),
                r#"printf '%s %s' "$OCTO_TEST_A" "$OCTO_TEST_B""#.into(),
            ],
            hooks: profile::AgentHooks::None,
            env: vec![
                ("OCTO_TEST_A".into(), "profile-a".into()),
                ("OCTO_TEST_B".into(), "profile-b".into()),
            ],
            prompt: profile::PromptMode::Typed,
        };
        let engine = Engine::new(EngineConfig {
            profiles: profile::merge(profile::builtin(), vec![custom]),
            ..EngineConfig::default()
        });
        assert_eq!(engine.profiles(), ["claude", "codex", "shell", "custom"]);

        let mut rx = engine.subscribe();
        let id = engine
            .spawn(SpawnRequest {
                env: vec![("OCTO_TEST_B".into(), "request-b".into())],
                ..SpawnRequest::profile("custom")
            })
            .unwrap();
        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            text.push_str(&output_text(std::slice::from_ref(ev), id));
            text.contains("profile-a request-b")
        });
    }

    #[test]
    fn resolve_command_adds_hooks_to_the_claude_profile() {
        let req = SpawnRequest::profile("claude");
        let command = resolve_builtin(&req, Some(Path::new("/usr/bin/octo")));
        assert_eq!(command.len(), 3);
        assert_eq!(command[..2], ["claude", "--settings"]);
        assert!(command[2].contains("'/usr/bin/octo' hook Stop"));
    }

    #[test]
    fn resolve_command_without_hooks_is_the_profile_command() {
        let req = SpawnRequest::profile("claude");
        assert_eq!(resolve_builtin(&req, None), ["claude"]);
    }

    #[test]
    fn resolve_command_leaves_a_custom_command_alone() {
        let req = SpawnRequest {
            command: vec!["claude".into(), "--resume".into()],
            ..SpawnRequest::profile("claude")
        };
        let command = resolve_builtin(&req, Some(Path::new("/usr/bin/octo")));
        assert_eq!(command, req.command);
    }

    #[test]
    fn resolve_command_adds_the_codex_hooks_before_the_prompt() {
        let req = SpawnRequest {
            prompt: Some("fix it".into()),
            ..SpawnRequest::profile("codex")
        };
        let octo = Path::new("/usr/bin/octo");
        let mut expected = vec!["codex".to_owned()];
        expected.extend(profile::hook_args(profile::AgentHooks::Codex, octo, None));
        expected.extend(["--".to_owned(), "fix it".to_owned()]);
        assert_eq!(resolve_builtin(&req, Some(octo)), expected);
    }

    #[test]
    fn restore_resumes_a_custom_codex_command_with_config_overrides() {
        let resume = |args: &[&str]| {
            let command: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
            let saved = SavedPane {
                name: "codex".into(),
                profile: "codex".into(),
                command: command.clone(),
                cwd: None,
                worktree: None,
                agent_session: Some("abc".into()),
                workspace: 0,
                pr: None,
                issue: None,
                pinned: false,
            };
            resume_command(&saved, &profile::builtin(), &command)
        };
        assert_eq!(resume(&["codex", "-c", "model=x"]), ["resume", "abc"]);
        assert!(resume(&["codex", "resume", "other"]).is_empty());
    }

    #[test]
    fn prompt_is_an_argument_for_claude_after_the_hook_args() {
        let req = SpawnRequest {
            prompt: Some("-fix it".into()),
            ..SpawnRequest::profile("claude")
        };
        let resolved =
            resolve_command(&req, &profile::builtin(), Some(Path::new("/usr/bin/octo"))).unwrap();
        assert_eq!(resolved.command[..2], ["claude", "--settings"]);
        assert_eq!(resolved.command[3..], ["--", "-fix it"]);
        assert_eq!(resolved.typed, None);
    }

    #[test]
    fn prompt_is_typed_for_a_custom_command_and_for_typed_profiles() {
        let custom = SpawnRequest {
            command: vec!["claude".into(), "--resume".into()],
            prompt: Some("go".into()),
            ..SpawnRequest::profile("claude")
        };
        let resolved = resolve_command(&custom, &profile::builtin(), None).unwrap();
        assert_eq!(resolved.command, custom.command);
        assert_eq!(resolved.typed.as_deref(), Some(b"go\r".as_slice()));

        let shell = SpawnRequest {
            prompt: Some("ls".into()),
            ..SpawnRequest::profile("shell")
        };
        let resolved = resolve_command(&shell, &profile::builtin(), None).unwrap();
        assert_eq!(resolved.command.len(), 1);
        assert_eq!(resolved.typed.as_deref(), Some(b"ls\r".as_slice()));
    }

    #[test]
    fn empty_prompt_counts_as_none() {
        let req = SpawnRequest {
            prompt: Some(String::new()),
            ..SpawnRequest::profile("claude")
        };
        let resolved = resolve_command(&req, &profile::builtin(), None).unwrap();
        assert_eq!(resolved.command, ["claude"]);
        assert_eq!(resolved.typed, None);
    }

    #[test]
    fn concurrent_changes_are_published_in_order() {
        const THREADS: usize = 8;
        const PROMPTS: usize = 50;
        let engine = Engine::new(EngineConfig::default());
        // It never accepts a paste, so the queue only grows.
        let pane = engine.spawn(sh("sleep 30")).unwrap();
        let mut events = engine.subscribe();
        std::thread::scope(|scope| {
            for _ in 0..THREADS {
                scope.spawn(|| {
                    for _ in 0..PROMPTS {
                        engine.queue(pane, "hi".to_owned()).unwrap();
                    }
                });
            }
        });
        let mut last = 0;
        while let Ok(event) = events.try_recv() {
            if let EngineEvent::PaneUpdated(info) = event {
                let queued = info.queued.len();
                assert!(queued >= last, "{queued} prompts published after {last}");
                last = queued;
            }
        }
        assert_eq!(last, THREADS * PROMPTS);
        engine.shutdown();
    }

    #[test]
    fn typed_prompt_reaches_the_pane_and_is_not_saved() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine
            .spawn(SpawnRequest {
                command: vec!["sh".into()],
                prompt: Some("echo hi$((1+1))".into()),
                ..SpawnRequest::profile("test")
            })
            .unwrap();
        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            text.push_str(&output_text(std::slice::from_ref(ev), id));
            text.contains("hi2")
        });
        let (_, saved) = engine.saved();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].command, ["sh"]);
        assert!(!format!("{saved:?}").contains("echo hi"));
    }

    #[test]
    fn spawn_into_workspace_uses_its_cwd() {
        let engine = Engine::new(EngineConfig::default());
        let ws = engine.create_workspace(Some("api".into()), Some("/tmp".into()));
        let id = engine
            .spawn(SpawnRequest {
                workspace: Some(ws),
                ..sh("sleep 5")
            })
            .unwrap();
        let info = engine.panes().into_iter().find(|p| p.id == id).unwrap();
        assert_eq!(info.workspace, ws);
        assert_eq!(info.cwd.as_deref(), Some("/tmp"));
        // The request's cwd wins over the workspace's.
        let id = engine
            .spawn(SpawnRequest {
                workspace: Some(ws),
                cwd: Some("/".into()),
                ..sh("sleep 5")
            })
            .unwrap();
        let info = engine.panes().into_iter().find(|p| p.id == id).unwrap();
        assert_eq!(info.cwd.as_deref(), Some("/"));
        // No workspace means the lowest id.
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let info = engine.panes().into_iter().find(|p| p.id == id).unwrap();
        assert_eq!(info.workspace, WorkspaceId(1));
        let unknown = SpawnRequest {
            workspace: Some(WorkspaceId(99)),
            ..sh("true")
        };
        assert!(matches!(
            engine.spawn(unknown),
            Err(CoreError::NoSuchWorkspace(_))
        ));
        engine.shutdown();
    }

    #[test]
    fn spawn_in_a_missing_folder_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = tmp.path().join("gone").to_string_lossy().into_owned();
        let engine = Engine::new(EngineConfig::default());
        for worktree in [false, true] {
            let request = SpawnRequest {
                cwd: Some(gone.clone()),
                worktree,
                ..sh("sleep 5")
            };
            let error = engine.spawn(request).unwrap_err();
            assert_eq!(error.to_string(), format!("no such folder: {gone}"));
        }
        assert!(engine.panes().is_empty());
    }

    #[test]
    fn close_workspace_kills_its_panes() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let ws = engine.create_workspace(None, None);
        assert_eq!(engine.workspaces().len(), 2);
        let kept = engine.spawn(sh("sleep 5")).unwrap();
        let doomed = engine
            .spawn(SpawnRequest {
                workspace: Some(ws),
                ..sh("sleep 5")
            })
            .unwrap();
        engine.close_workspace(ws).unwrap();
        let ids: Vec<PaneId> = engine.panes().iter().map(|p| p.id).collect();
        assert_eq!(ids, [kept]);
        assert_eq!(engine.workspaces().len(), 1);
        let seen = wait_for(
            &mut rx,
            |e| matches!(e, EngineEvent::PaneRemoved(p) if *p == doomed),
        );
        assert!(
            seen.iter()
                .any(|e| matches!(e, EngineEvent::WorkspaceRemoved(w) if *w == ws))
        );
        engine.shutdown();
    }

    #[test]
    fn restore_workspaces_replaces_main_and_saved_indexes_them() {
        let engine = Engine::new(EngineConfig::default());
        assert_eq!(engine.restore_workspaces(&[]), [WorkspaceId(1)]);
        let saved = [
            SavedWorkspace {
                name: "a".into(),
                cwd: None,
                auto_named: false,
            },
            SavedWorkspace {
                name: "b".into(),
                cwd: Some("/tmp".into()),
                auto_named: false,
            },
        ];
        let ids = engine.restore_workspaces(&saved);
        assert_eq!(ids, [WorkspaceId(1), WorkspaceId(2)]);
        assert_eq!(engine.create_workspace(None, None), WorkspaceId(3));
        engine
            .spawn(SpawnRequest {
                workspace: Some(ids[1]),
                ..sh("sleep 5")
            })
            .unwrap();
        let (workspaces, panes) = engine.saved();
        assert_eq!(workspaces[..2], saved);
        assert_eq!(panes[0].workspace, 1);
        engine.shutdown();
    }

    #[test]
    fn cannot_close_last_workspace() {
        let engine = Engine::new(EngineConfig::default());
        assert!(matches!(
            engine.close_workspace(WorkspaceId(1)),
            Err(CoreError::LastWorkspace)
        ));
        assert!(matches!(
            engine.close_workspace(WorkspaceId(9)),
            Err(CoreError::NoSuchWorkspace(_))
        ));
        engine.rename_workspace(WorkspaceId(1), "x".into()).unwrap();
        assert_eq!(engine.workspaces()[0].name, "x");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn shell_folder_is_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap();
        let dir = dir.to_str().unwrap();
        let engine = Engine::new(EngineConfig::default());
        let start = SpawnRequest {
            cwd: Some("/".into()),
            ..SpawnRequest::profile("shell")
        };
        let shell = engine.spawn(start).unwrap();
        let agent = engine
            .spawn(SpawnRequest {
                cwd: Some("/".into()),
                ..sh("cd /tmp && sleep 5")
            })
            .unwrap();
        engine
            .write(shell, format!("cd '{dir}'\r").into_bytes())
            .unwrap();
        let cwd = |id| {
            let pane = engine.panes().into_iter().find(|p| p.id == id);
            pane.and_then(|p| p.cwd)
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while cwd(shell).as_deref() != Some(dir) {
            assert!(Instant::now() < deadline, "shell is in {:?}", cwd(shell));
            std::thread::sleep(Duration::from_millis(20));
            engine.tick(Instant::now());
        }
        assert_eq!(cwd(agent).as_deref(), Some("/"));
        let (_, saved) = engine.saved();
        assert_eq!(saved[0].cwd.as_deref(), Some(dir));
        engine.shutdown();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn workspace_name_follows_the_project() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let repo = |name: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(dir.join(".git")).unwrap();
            dir.to_str().unwrap().to_string()
        };
        let (api, web, other_api) = (repo("api"), repo("web"), repo("old/api"));
        let engine = Engine::new(EngineConfig::default());
        let name = |engine: &Engine, id| {
            let found = engine.workspaces().into_iter().find(|w| w.id == id);
            found.map(|w| w.name).unwrap()
        };
        let start = |engine: &Engine, workspace, cwd: &str, profile: &str| {
            let request = SpawnRequest {
                workspace: Some(workspace),
                cwd: Some(cwd.into()),
                ..SpawnRequest::profile(profile)
            };
            engine.spawn(request).unwrap()
        };

        // `main` was named, so it stays.
        start(&engine, WorkspaceId(1), &api, "shell");
        assert_eq!(name(&engine, WorkspaceId(1)), "main");

        let first = engine.create_workspace(None, None);
        let shell = start(&engine, first, &api, "shell");
        assert_eq!(name(&engine, first), "api");
        // Another pane in another project doesn't take over.
        start(&engine, first, &web, "shell");
        assert_eq!(name(&engine, first), "api");

        // A name already taken gets a number.
        let second = engine.create_workspace(None, None);
        start(&engine, second, &other_api, "shell");
        assert_eq!(name(&engine, second), "api-2");

        // A shell's `cd` renames.
        engine
            .write(shell, format!("cd '{web}'\r").into_bytes())
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while name(&engine, first) != "web" {
            assert!(Instant::now() < deadline, "still {}", name(&engine, first));
            std::thread::sleep(Duration::from_millis(20));
            engine.tick(Instant::now());
        }

        engine.rename_workspace(second, "mine".into()).unwrap();
        start(&engine, second, &web, "shell");
        assert_eq!(name(&engine, second), "mine");

        let (saved, _) = engine.saved();
        let auto: Vec<bool> = saved.iter().map(|w| w.auto_named).collect();
        assert_eq!(auto, [false, true, false]);
        let restored = Engine::new(EngineConfig::default());
        restored.restore_workspaces(&saved);
        assert_eq!(restored.saved().0, saved);
        engine.shutdown();
    }

    /// Collects events until `pred` matches or the timeout passes.
    fn wait_for(
        rx: &mut broadcast::Receiver<EngineEvent>,
        mut pred: impl FnMut(&EngineEvent) -> bool,
    ) -> Vec<EngineEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut seen = Vec::new();
        while Instant::now() < deadline {
            match rx.try_recv() {
                Ok(ev) => {
                    let done = pred(&ev);
                    seen.push(ev);
                    if done {
                        return seen;
                    }
                }
                Err(broadcast::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("event stream error: {e}"),
            }
        }
        panic!("timed out; saw {seen:?}");
    }

    fn output_text(events: &[EngineEvent], pane: PaneId) -> String {
        let mut s = String::new();
        for ev in events {
            if let EngineEvent::Output { pane: p, data, .. } = ev
                && *p == pane
            {
                s.push_str(&String::from_utf8_lossy(data));
            }
        }
        s
    }

    #[test]
    fn spawns_and_reports_output_and_exit() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(sh("printf hello; exit 3")).unwrap();
        let events = wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
        );
        assert!(matches!(events[0], EngineEvent::PaneAdded(ref i) if i.id == id));
        assert!(output_text(&events, id).contains("hello"));
        assert_eq!(
            engine.panes()[0].state,
            AgentState::Exited { code: Some(3) }
        );
    }

    #[test]
    fn styled_tail_carries_colors() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine
            .spawn(sh(r"printf '\033[31mred\033[0m'; sleep 5"))
            .unwrap();
        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            if let EngineEvent::Output { data, .. } = ev {
                text.push_str(&String::from_utf8_lossy(data));
            }
            text.contains("red")
        });
        let lines = engine.styled_tail(id, 10).unwrap();
        assert_eq!(lines[0][0].text, "red");
        assert_eq!(lines[0][0].fg, crate::term::Color::Idx(1));
        assert!(engine.styled_tail(PaneId(999), 10).is_none());
    }

    #[test]
    fn input_reaches_the_process_and_snapshot_shows_it() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine
            .spawn(sh("read line; echo got:$line; sleep 5"))
            .unwrap();
        engine.write(id, b"abc\r".to_vec()).unwrap();
        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            if let EngineEvent::Output { data, .. } = ev {
                text.push_str(&String::from_utf8_lossy(data));
            }
            text.contains("got:abc")
        });
        let snap = engine.snapshot(id).unwrap();
        assert!(String::from_utf8_lossy(&snap.data).contains("got:abc"));
        assert!(snap.seq > 0);
        engine.close(id).unwrap();
        assert!(engine.panes().is_empty());
    }

    #[test]
    fn resize_emits_snapshot_with_new_size() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let mut rx = engine.subscribe();
        let size = Size {
            rows: 40,
            cols: 100,
        };
        engine.resize(size, &[PaneSize { pane: id, size }]);
        let events = wait_for(&mut rx, |ev| matches!(ev, EngineEvent::Snapshot(_)));
        let Some(EngineEvent::Snapshot(snap)) = events.last() else {
            unreachable!()
        };
        assert_eq!((snap.pane, snap.size), (id, size));
        engine.shutdown();
    }

    #[test]
    fn resize_leaves_unlisted_panes_alone() {
        let engine = Engine::new(EngineConfig::default());
        let a = engine.spawn(sh("sleep 5")).unwrap();
        let b = engine.spawn(sh("sleep 5")).unwrap();
        let size = Size { rows: 10, cols: 30 };
        let default = Size {
            rows: 40,
            cols: 100,
        };
        engine.resize(default, &[PaneSize { pane: a, size }]);
        let size_of = |id| lock(&engine.pane(id).unwrap().state).emulator.size();
        assert_eq!(size_of(a), size);
        assert_eq!(size_of(b), Size::DEFAULT);
        assert_eq!(engine.size(), default);
        engine.shutdown();
    }

    #[test]
    fn hooks_drive_state() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        assert_eq!(engine.panes()[0].state, AgentState::Waiting);
        engine.shutdown();
    }

    #[test]
    fn rename_pane_updates_info_and_saved() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(sh("sleep 5")).unwrap();
        engine.rename_pane(id, "  reviewer  ".into()).unwrap();
        assert_eq!(engine.panes()[0].name, "reviewer");
        assert_eq!(engine.saved().1[0].name, "reviewer");
        let events = wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.name == "reviewer"),
        );
        assert!(!events.is_empty());
        assert!(matches!(
            engine.rename_pane(PaneId(999), "x".into()),
            Err(CoreError::NoSuchPane(_))
        ));
        engine.shutdown();
    }

    #[test]
    fn rename_pane_rejects_empty() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let before = engine.panes()[0].name.clone();
        assert!(matches!(
            engine.rename_pane(id, "   ".into()),
            Err(CoreError::EmptyName)
        ));
        assert_eq!(engine.panes()[0].name, before);
        engine.shutdown();
    }

    #[test]
    fn pin_pane_updates_info_and_saved() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(sh("sleep 5")).unwrap();
        assert!(!engine.panes()[0].pinned);
        engine.pin_pane(id, true).unwrap();
        assert!(engine.panes()[0].pinned);
        assert!(engine.saved().1[0].pinned);
        let events = wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.pinned),
        );
        assert!(!events.is_empty());
        engine.pin_pane(id, false).unwrap();
        assert!(!engine.panes()[0].pinned);
        assert!(!engine.saved().1[0].pinned);
        assert!(matches!(
            engine.pin_pane(PaneId(999), true),
            Err(CoreError::NoSuchPane(_))
        ));
        engine.shutdown();
    }

    #[test]
    fn pin_pane_survives_restart() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(sh("true")).unwrap();
        engine.pin_pane(id, true).unwrap();
        wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.id == id && info.state.is_exited()),
        );
        engine.restart(id, false).unwrap();
        assert!(engine.panes()[0].pinned);
        engine.shutdown();
    }

    /// The pane ids, in the user's order.
    fn ordered(engine: &Engine) -> Vec<PaneId> {
        let mut panes = engine.panes();
        panes.sort_by_key(|p| (p.order, p.id));
        panes.into_iter().map(|p| p.id).collect()
    }

    fn three_panes(engine: &Engine) -> [PaneId; 3] {
        [(); 3].map(|()| engine.spawn(sh("sleep 5")).unwrap())
    }

    #[test]
    fn move_pane_down_and_up() {
        let engine = Engine::new(EngineConfig::default());
        let [a, b, c] = three_panes(&engine);
        engine.move_pane(a, c).unwrap();
        assert_eq!(ordered(&engine), [b, c, a]);
        engine.move_pane(a, b).unwrap();
        assert_eq!(ordered(&engine), [a, b, c]);
        engine.move_pane(b, b).unwrap();
        assert_eq!(ordered(&engine), [a, b, c]);
        assert!(matches!(
            engine.move_pane(a, PaneId(999)),
            Err(CoreError::NoSuchPane(_))
        ));
        engine.shutdown();
    }

    #[test]
    fn move_pane_rejects_other_workspace() {
        let engine = Engine::new(EngineConfig::default());
        let a = engine.spawn(sh("sleep 5")).unwrap();
        let other = engine.create_workspace(None, None);
        let b = engine
            .spawn(SpawnRequest {
                workspace: Some(other),
                ..sh("sleep 5")
            })
            .unwrap();
        assert!(matches!(
            engine.move_pane(a, b),
            Err(CoreError::OtherWorkspace)
        ));
        assert_eq!(ordered(&engine), [a, b]);
        engine.shutdown();
    }

    #[test]
    fn move_pane_order_is_saved() {
        let engine = Engine::new(EngineConfig::default());
        let [a, b, c] = three_panes(&engine);
        for (id, name) in [(a, "a"), (b, "b"), (c, "c")] {
            engine.rename_pane(id, name.into()).unwrap();
        }
        engine.move_pane(c, a).unwrap();
        let names: Vec<String> = engine.saved().1.into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["c", "a", "b"]);
        engine.shutdown();
    }

    #[test]
    fn move_pane_order_survives_restart() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let a = engine.spawn(sh("true")).unwrap();
        let b = engine.spawn(sh("sleep 5")).unwrap();
        engine.move_pane(b, a).unwrap();
        wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.id == a && info.state.is_exited()),
        );
        engine.restart(a, false).unwrap();
        assert_eq!(ordered(&engine), [b, a]);
        engine.shutdown();
    }

    #[test]
    fn move_pane_keeps_new_panes_last() {
        let engine = Engine::new(EngineConfig::default());
        let [a, b, c] = three_panes(&engine);
        engine.move_pane(c, a).unwrap();
        let d = engine.spawn(sh("sleep 5")).unwrap();
        assert_eq!(ordered(&engine), [c, a, b, d]);
        engine.shutdown();
    }

    /// The workspace ids, in the user's order.
    fn workspace_order(engine: &Engine) -> Vec<WorkspaceId> {
        engine.workspaces().into_iter().map(|w| w.id).collect()
    }

    fn three_workspaces(engine: &Engine) -> [WorkspaceId; 3] {
        let b = engine.create_workspace(Some("b".into()), None);
        let c = engine.create_workspace(Some("c".into()), None);
        [WorkspaceId(1), b, c]
    }

    #[test]
    fn move_workspace_left_and_right() {
        let engine = Engine::new(EngineConfig::default());
        let [a, b, c] = three_workspaces(&engine);
        engine.move_workspace(a, c).unwrap();
        assert_eq!(workspace_order(&engine), [b, c, a]);
        engine.move_workspace(a, b).unwrap();
        assert_eq!(workspace_order(&engine), [a, b, c]);
        engine.move_workspace(b, b).unwrap();
        assert_eq!(workspace_order(&engine), [a, b, c]);
        let unknown = WorkspaceId(999);
        for (from, to) in [(a, unknown), (unknown, a), (unknown, unknown)] {
            assert!(matches!(
                engine.move_workspace(from, to),
                Err(CoreError::NoSuchWorkspace(_))
            ));
        }
    }

    #[test]
    fn move_workspace_order_is_saved() {
        let engine = Engine::new(EngineConfig::default());
        let [a, _, c] = three_workspaces(&engine);
        let pane = engine
            .spawn(SpawnRequest {
                workspace: Some(c),
                ..sh("sleep 5")
            })
            .unwrap();
        engine.rename_pane(pane, "in c".into()).unwrap();
        engine.move_workspace(c, a).unwrap();
        let (workspaces, panes) = engine.saved();
        let names: Vec<&str> = workspaces.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["c", "main", "b"]);
        assert_eq!(workspaces[panes[0].workspace].name, "c");
        engine.shutdown();
    }

    #[test]
    fn move_workspace_keeps_new_ones_last() {
        let engine = Engine::new(EngineConfig::default());
        let [a, b, c] = three_workspaces(&engine);
        engine.move_workspace(c, a).unwrap();
        let d = engine.create_workspace(None, None);
        assert_eq!(workspace_order(&engine), [c, a, b, d]);
    }

    #[test]
    fn move_workspace_sets_the_default() {
        let engine = Engine::new(EngineConfig::default());
        let [a, _, c] = three_workspaces(&engine);
        engine.move_workspace(c, a).unwrap();
        let pane = engine.spawn(sh("sleep 5")).unwrap();
        let info = engine.panes().into_iter().find(|p| p.id == pane).unwrap();
        assert_eq!(info.workspace, c);
        engine.shutdown();
    }

    #[test]
    fn spawned_at_is_set_at_spawn_and_survives_state_changes() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let info = engine.panes()[0].clone();
        assert!(info.spawned_at > 0);
        assert_eq!(info.spawned_at, info.state_since);
        std::thread::sleep(std::time::Duration::from_millis(5));
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        let after = &engine.panes()[0];
        assert!(after.state_since > info.state_since);
        assert_eq!(after.spawned_at, info.spawned_at);
        engine.shutdown();
    }

    #[test]
    fn hook_state_change_moves_state_since_forward() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let started = engine.panes()[0].state_since;
        assert!(started > 0);
        std::thread::sleep(std::time::Duration::from_millis(5));
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        let info = &engine.panes()[0];
        assert_eq!(info.state, AgentState::Waiting);
        assert!(info.state_since > started);
        engine.shutdown();
    }

    fn act(kind: ActivityKind, text: &str) -> Option<Activity> {
        Some(Activity {
            kind,
            text: text.into(),
        })
    }

    #[test]
    fn hook_activity_is_published_and_replaced() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        engine.hook(id, HookEvent::Working, None, None).unwrap();
        let mut rx = engine.subscribe();

        let tool = act(ActivityKind::Tool, "Edit src/pane.rs");
        engine
            .hook(id, HookEvent::Working, None, tool.clone())
            .unwrap();
        assert!(matches!(rx.try_recv(), Ok(EngineEvent::PaneUpdated(i)) if i.activity == tool));
        engine.hook(id, HookEvent::Working, None, None).unwrap();
        assert!(matches!(rx.try_recv(), Ok(EngineEvent::PaneUpdated(i)) if i.activity.is_none()));
        // The engine cuts long text again.
        let long = "x".repeat(200);
        engine
            .hook(id, HookEvent::Working, None, act(ActivityKind::Tool, &long))
            .unwrap();
        let text = engine.panes()[0].activity.clone().unwrap().text;
        assert_eq!(text.chars().count(), MAX_ACTIVITY_CHARS);
        engine.shutdown();
    }

    #[test]
    fn state_change_clears_activity() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let perm = act(ActivityKind::Permission, "needs permission");
        engine
            .hook(id, HookEvent::Waiting, None, perm.clone())
            .unwrap();
        assert_eq!(engine.panes()[0].activity, perm);
        engine.hook(id, HookEvent::Idle, None, None).unwrap();
        assert_eq!(engine.panes()[0].activity, None);
        engine.shutdown();
    }

    #[test]
    fn hook_session_is_kept_and_announced_once() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let session = || lock(&engine.pane(id).unwrap().state).agent_session.clone();
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        let mut rx = engine.subscribe();
        let report = |session: Option<&str>| {
            let session = session.map(str::to_owned);
            engine.hook(id, HookEvent::Waiting, session, None).unwrap();
        };

        report(Some("abc"));
        report(Some("abc"));
        // A report without an id doesn't forget the one we have.
        report(None);

        assert!(matches!(rx.try_recv(), Ok(EngineEvent::PaneUpdated(_))));
        assert!(rx.try_recv().is_err());
        assert_eq!(session().as_deref(), Some("abc"));
        engine.shutdown();
    }

    /// An agent that takes bracketed paste and prints what it receives.
    fn prompt_reader(engine: &Engine) -> (PaneId, broadcast::Receiver<EngineEvent>) {
        let mut rx = engine.subscribe();
        let id = engine
            .spawn(sh("stty -echo; printf '\\033[?2004hready'; cat -v"))
            .unwrap();
        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            text.push_str(&output_text(std::slice::from_ref(ev), id));
            text.contains("ready")
        });
        (id, rx)
    }

    fn queued(engine: &Engine) -> Vec<String> {
        engine.panes()[0].queued.clone()
    }

    /// Submits the pasted prompt and waits for the program to read the line.
    fn submit(engine: &Engine, id: PaneId, rx: &mut broadcast::Receiver<EngineEvent>, text: &str) {
        engine.tick(Instant::now() + Duration::from_secs(1));
        let want = format!("{text}^[[201~\r\n");
        let mut out = String::new();
        wait_for(rx, |ev| {
            out.push_str(&output_text(std::slice::from_ref(ev), id));
            out.contains(&want)
        });
    }

    #[test]
    fn queued_prompts_are_delivered_one_per_turn() {
        let engine = Engine::new(EngineConfig::default());
        let (id, mut rx) = prompt_reader(&engine);
        engine.hook(id, HookEvent::Working, None, None).unwrap();
        engine.queue(id, "one".into()).unwrap();
        engine.queue(id, "two".into()).unwrap();
        engine.tick(Instant::now());
        assert_eq!(queued(&engine), ["one", "two"]);

        let done = act(ActivityKind::TurnDone, "Turn finished");
        engine.hook(id, HookEvent::Waiting, None, done).unwrap();
        assert_eq!(queued(&engine), ["two"]);
        submit(&engine, id, &mut rx, "one");
        engine.tick(Instant::now() + Duration::from_secs(2));
        assert_eq!(queued(&engine), ["two"]);

        engine.hook(id, HookEvent::Working, None, None).unwrap();
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        assert!(queued(&engine).is_empty());
        submit(&engine, id, &mut rx, "two");
        engine.shutdown();
    }

    #[test]
    fn only_a_finished_turn_is_settled_by_looking_at_it() {
        let engine = Engine::new(EngineConfig::default());
        let (id, _rx) = prompt_reader(&engine);
        let info = || engine.panes().into_iter().find(|p| p.id == id).unwrap();
        let hook = |event, activity| engine.hook(id, event, None, activity).unwrap();
        for kind in [ActivityKind::Permission, ActivityKind::Question] {
            hook(HookEvent::Waiting, act(kind, "?"));
            engine.pointer(id, b"\x1b[<35;1;1M".to_vec()).unwrap();
            engine.seen(id).unwrap();
            // Nor does the reminder hide what it asks.
            hook(HookEvent::Reminder, act(ActivityKind::TurnDone, "idle"));
            assert_eq!(info().state, AgentState::Waiting);
            assert_eq!(info().activity, act(kind, "?"));
        }

        hook(HookEvent::Waiting, act(ActivityKind::TurnDone, "done"));
        engine.pointer(id, b"\x1b[<35;1;1M".to_vec()).unwrap();
        assert_eq!(info().state, AgentState::Waiting);
        engine.seen(id).unwrap();
        assert_eq!(info().state, AgentState::Idle);
        hook(HookEvent::Reminder, act(ActivityKind::TurnDone, "idle"));
        assert_eq!(info().state, AgentState::Idle);
        assert_eq!(info().activity, None);
        engine.shutdown();
    }

    #[test]
    fn queue_to_an_idle_agent_is_sent_at_once() {
        let engine = Engine::new(EngineConfig::default());
        let (id, mut rx) = prompt_reader(&engine);
        engine.hook(id, HookEvent::Idle, None, None).unwrap();
        engine.queue(id, "go".into()).unwrap();
        assert!(queued(&engine).is_empty());
        submit(&engine, id, &mut rx, "go");
        engine.shutdown();
    }

    #[test]
    fn queue_is_held_at_a_permission_prompt_even_after_a_key() {
        let engine = Engine::new(EngineConfig::default());
        let (id, _rx) = prompt_reader(&engine);
        engine.hook(id, HookEvent::Working, None, None).unwrap();
        engine.queue(id, "later".into()).unwrap();
        let perm = act(ActivityKind::Permission, "needs permission");
        engine.hook(id, HookEvent::Waiting, None, perm).unwrap();
        assert_eq!(queued(&engine), ["later"]);
        // Moving in the dialog makes the agent look idle.
        engine.write(id, b"\x1b[B".to_vec()).unwrap();
        engine.tick(Instant::now());
        assert_eq!(queued(&engine), ["later"]);

        engine.hook(id, HookEvent::Working, None, None).unwrap();
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        assert!(queued(&engine).is_empty());
        engine.shutdown();
    }

    #[test]
    fn answer_prompt_only_answers_the_prompt_it_was_shown() {
        let engine = Engine::new(EngineConfig::default());
        let (id, mut rx) = prompt_reader(&engine);
        let since = || engine.panes()[0].state_since;
        let refused = |since, key| engine.answer_prompt(id, since, key).unwrap_err();

        let done = act(ActivityKind::TurnDone, "Turn finished");
        engine.hook(id, HookEvent::Waiting, None, done).unwrap();
        assert!(matches!(refused(since(), b'1'), CoreError::Queue(_)));

        engine.hook(id, HookEvent::Working, None, None).unwrap();
        let perm = act(ActivityKind::Permission, "needs permission");
        engine.hook(id, HookEvent::Waiting, None, perm).unwrap();
        assert!(matches!(refused(since() - 1, b'1'), CoreError::Stale));
        assert!(matches!(refused(since(), b'y'), CoreError::Queue(_)));
        assert_eq!(engine.panes()[0].state, AgentState::Waiting);

        let shown = since();
        engine.answer_prompt(id, shown, b'2').unwrap();
        // A second tap must not type into whatever came next.
        std::thread::sleep(Duration::from_millis(5));
        assert!(engine.answer_prompt(id, shown, b'2').is_err());
        engine.write(id, b"\r".to_vec()).unwrap();
        let mut out = String::new();
        wait_for(&mut rx, |ev| {
            out.push_str(&output_text(std::slice::from_ref(ev), id));
            out.contains("2\r\n")
        });
        assert!(!out.contains("22"));
        engine.shutdown();
    }

    #[test]
    fn interrupt_only_stops_a_working_agent() {
        let engine = Engine::new(EngineConfig::default());
        let (id, mut rx) = prompt_reader(&engine);
        let since = || engine.panes()[0].state_since;
        let refused = |since| engine.interrupt(id, since).unwrap_err();

        engine.hook(id, HookEvent::Idle, None, None).unwrap();
        assert!(matches!(refused(since()), CoreError::Queue(_)));

        engine.hook(id, HookEvent::Working, None, None).unwrap();
        let perm = act(ActivityKind::Permission, "needs permission");
        engine.hook(id, HookEvent::Waiting, None, perm).unwrap();
        assert!(matches!(refused(since()), CoreError::Queue(_)));

        engine.hook(id, HookEvent::Working, None, None).unwrap();
        assert!(matches!(refused(since() - 1), CoreError::Stale));
        engine.interrupt(id, since()).unwrap();
        engine.write(id, b"\r".to_vec()).unwrap();
        let mut out = String::new();
        wait_for(&mut rx, |ev| {
            out.push_str(&output_text(std::slice::from_ref(ev), id));
            out.contains("^[\r\n")
        });
        // None of the refused calls typed anything.
        assert_eq!(out.matches("^[").count(), 1);
        engine.shutdown();
    }

    #[test]
    fn interrupt_refuses_a_shell() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(SpawnRequest::profile("shell")).unwrap();
        let since = engine.panes()[0].state_since;
        assert!(matches!(
            engine.interrupt(id, since),
            Err(CoreError::Queue("a shell has no turns"))
        ));
        engine.shutdown();
    }

    /// An agent that shows a menu of `count` options and prints what it receives.
    fn menu_reader(engine: &Engine, count: u8) -> (PaneId, broadcast::Receiver<EngineEvent>) {
        let rows: String = (1..=count)
            .map(|n| format!("{} {n}. Option {n}\\n", if n == 1 { '>' } else { ' ' }))
            .collect();
        let mut rx = engine.subscribe();
        let script = format!("stty -echo; printf '{rows}\\nEsc to cancel ready'; cat -v");
        let id = engine.spawn(sh(&script)).unwrap();
        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            text.push_str(&output_text(std::slice::from_ref(ev), id));
            text.contains("ready")
        });
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        (id, rx)
    }

    #[test]
    fn choose_sends_the_digit_of_the_option() {
        let engine = Engine::new(EngineConfig::default());
        let (id, mut rx) = menu_reader(&engine, 3);
        let menu = engine.menu(id).unwrap();
        assert_eq!(menu.options.len(), 3);
        engine.choose(id, &menu.id, Some(2)).unwrap();
        engine.write(id, b"\r".to_vec()).unwrap();
        let mut out = String::new();
        wait_for(&mut rx, |ev| {
            out.push_str(&output_text(std::slice::from_ref(ev), id));
            out.contains("2\r\n")
        });
        engine.shutdown();
    }

    #[test]
    fn choose_answers_the_next_question_of_the_same_prompt() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine
            .spawn(sh("stty -icanon -echo; \
                 printf '> 1. SQLite\\n  2. Postgres\\n\\nEsc to cancel'; \
                 dd bs=1 count=1 2>/dev/null; sleep 0.5; \
                 printf '\\033[2J\\033[H> 1. Plain\\n  2. JSON\\n\\nEsc to cancel second'; \
                 sleep 30"))
            .unwrap();
        let mut text = String::new();
        let mut until = |rx: &mut broadcast::Receiver<EngineEvent>, needle: &str| {
            wait_for(rx, |ev| {
                text.push_str(&output_text(std::slice::from_ref(ev), id));
                text.contains(needle)
            });
        };
        until(&mut rx, "cancel");
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        let first = engine.menu(id).unwrap();
        engine.choose(id, &first.id, Some(1)).unwrap();
        // Still on screen until the agent redraws: a second tap is refused.
        assert!(matches!(
            engine.choose(id, &first.id, Some(1)),
            Err(CoreError::Stale)
        ));

        // No hook fires between the questions, so the pane stays idle.
        until(&mut rx, "second");
        assert_eq!(engine.panes()[0].state, AgentState::Idle);
        let second = engine.menu(id).unwrap();
        assert_eq!(second.options[0].label, "Plain");
        engine.choose(id, &second.id, Some(2)).unwrap();
        engine.shutdown();
    }

    #[test]
    fn choose_moves_the_cursor_of_a_menu_without_numbers() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine
            .spawn(sh("stty -echo; \
                 printf 'Trust?\\n\\n   No\\n \\342\\235\\257 Maybe\\n   Yes\\n\\nEnter to confirm'; \
                 cat -v"))
            .unwrap();
        let mut out = String::new();
        let mut until = |rx: &mut broadcast::Receiver<EngineEvent>, needle: &str| {
            wait_for(rx, |ev| {
                out.push_str(&output_text(std::slice::from_ref(ev), id));
                out.contains(needle)
            });
        };
        until(&mut rx, "confirm");
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        let menu = engine.menu(id).unwrap();
        assert_eq!((menu.selected, menu.numbered), (1, false));
        engine.choose(id, &menu.id, Some(3)).unwrap();
        until(&mut rx, "^[[B\r\n");
        assert_eq!(
            menu_keys(&menu, 0).unwrap(),
            b"\x1b[A\r",
            "up to an option above the cursor"
        );
        assert_eq!(menu_keys(&menu, 1).unwrap(), b"\r", "Enter on the cursor");
        engine.shutdown();
    }

    #[test]
    fn check_keys_tick_with_space_between_arrows_then_confirm() {
        let screen = "  1. [x] One\n❯ 2. [ ] Two\n  3. [ ] Three\n  4. [ ] Type something else\n     Submit\n\nesc to cancel\n";
        let menu = prompt::menu(screen).unwrap();
        let (up, down) = ("\x1b[A", "\x1b[B");
        let keys = |picks: &[usize]| String::from_utf8(check_keys(&menu, picks).unwrap()).unwrap();
        // Untick One, tick Three: never two characters in a row.
        assert_eq!(keys(&[2]), format!("{up} {down}{down} {down}{down}\r"));
        // Already as wanted: only go to Submit.
        assert_eq!(keys(&[0]), format!("{down}{down}{down}\r"));
        assert_eq!(keys(&[0, 1]), format!(" {down}{down}{down}\r"));
        assert!(matches!(
            check_keys(&menu, &[3]),
            Err(CoreError::Queue("that option needs typing at the computer"))
        ));
        let plain = prompt::menu("❯ 1. One\n  2. Two\n").unwrap();
        assert!(check_keys(&plain, &[0]).is_err());
    }

    #[test]
    fn check_sends_the_keys_and_choose_refuses_checkboxes() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine
            .spawn(sh("stty -echo; \
                 printf '\\342\\235\\257 1. [ ] One\\n  2. [ ] Two\\n     Submit\\n\\nesc to cancel'; \
                 cat -v"))
            .unwrap();
        let mut out = String::new();
        let mut until = |rx: &mut broadcast::Receiver<EngineEvent>, needle: &str| {
            wait_for(rx, |ev| {
                out.push_str(&output_text(std::slice::from_ref(ev), id));
                out.contains(needle)
            });
        };
        until(&mut rx, "cancel");
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        let menu = engine.menu(id).unwrap();
        assert!(matches!(
            engine.choose(id, &menu.id, Some(2)),
            Err(CoreError::Queue(_))
        ));
        assert!(matches!(
            engine.check(id, &menu.id, &[7]),
            Err(CoreError::Queue("no such option"))
        ));
        engine.check(id, &menu.id, &[2]).unwrap();
        until(&mut rx, "^[[B ^[[B\r\n");
        engine.shutdown();
    }

    #[test]
    fn choose_cancels_with_escape() {
        let engine = Engine::new(EngineConfig::default());
        let (id, mut rx) = menu_reader(&engine, 3);
        let menu = engine.menu(id).unwrap();
        engine.choose(id, &menu.id, None).unwrap();
        engine.write(id, b"\r".to_vec()).unwrap();
        let mut out = String::new();
        wait_for(&mut rx, |ev| {
            out.push_str(&output_text(std::slice::from_ref(ev), id));
            out.contains("^[\r\n")
        });
        engine.shutdown();
    }

    #[test]
    fn choose_sends_nothing_for_another_menu_or_a_bad_option() {
        let engine = Engine::new(EngineConfig::default());
        let (id, mut rx) = menu_reader(&engine, 10);
        let menu = engine.menu(id).unwrap();
        let refused = |menu: &str, n| engine.choose(id, menu, Some(n)).unwrap_err();
        assert!(matches!(refused("0000000000000000", 1), CoreError::Stale));
        assert!(matches!(
            refused(&menu.id, 11),
            CoreError::Queue("no such option")
        ));
        assert!(matches!(
            refused(&menu.id, 10),
            CoreError::Queue("option out of reach")
        ));
        engine.write(id, b"end\r".to_vec()).unwrap();
        let mut out = String::new();
        wait_for(&mut rx, |ev| {
            out.push_str(&output_text(std::slice::from_ref(ev), id));
            out.contains("end\r\n")
        });
        assert!(!out.contains("1end") && !out.contains("0end"));
        engine.shutdown();
    }

    #[test]
    fn choose_in_wait_refuses_the_same_menu_in_a_later_wait() {
        let engine = Engine::new(EngineConfig::default());
        let (id, _rx) = menu_reader(&engine, 3);
        let menu = engine.menu(id).unwrap();
        let first = engine.panes()[0].state_since;

        std::thread::sleep(Duration::from_millis(5));
        engine.hook(id, HookEvent::Working, None, None).unwrap();
        std::thread::sleep(Duration::from_millis(5));
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        let second = engine.panes()[0].state_since;
        assert_ne!(first, second);
        assert_eq!(engine.menu(id).unwrap().id, menu.id);

        assert!(matches!(
            engine.choose_in_wait(id, first, &menu.id, 1),
            Err(CoreError::Stale)
        ));
        engine.choose_in_wait(id, second, &menu.id, 1).unwrap();
        engine.shutdown();
    }

    #[test]
    fn choose_finds_no_menu_on_a_busy_pane() {
        let engine = Engine::new(EngineConfig::default());
        let (id, _rx) = menu_reader(&engine, 3);
        let menu = engine.menu(id).unwrap();
        engine.hook(id, HookEvent::Working, None, None).unwrap();
        assert_eq!(engine.menu(id), None);
        assert!(matches!(
            engine.choose(id, &menu.id, Some(1)),
            Err(CoreError::Stale)
        ));
        engine.shutdown();
    }

    #[test]
    fn codex_panes_are_the_ones_that_only_report_turn_ends() {
        let judge = |profile: &str, command: &[&str], hooks: bool| {
            let req = SpawnRequest {
                command: command.iter().map(|s| (*s).to_owned()).collect(),
                ..SpawnRequest::profile(profile)
            };
            let profiles = profile::builtin();
            let octo = hooks.then(|| Path::new("/usr/bin/octo"));
            let command = resolve_command(&req, &profiles, octo).unwrap().command;
            (
                runs_codex(&profiles, &req, &command),
                reports_only_turn_ends(&profiles, &req, &command, hooks),
            )
        };
        let by_hand: &[&str] = &["/opt/bin/codex", "-c", "model=x"];
        for hooks in [false, true] {
            // A custom command gets no hooks.
            assert_eq!(judge("shell", by_hand, hooks), (true, true));
            assert_eq!(judge("codex", &["claude"], hooks), (false, false));
            assert_eq!(judge("claude", &[], hooks), (false, false));
            assert_eq!(judge("shell", &[], hooks), (false, false));
        }
        assert_eq!(judge("codex", &[], false), (true, true));
        // With hooks it says more, but its dialogs are still looked for.
        assert_eq!(judge("codex", &[], true), (true, false));
    }

    #[test]
    fn codex_works_again_after_its_first_turn_and_takes_one_prompt_per_turn() {
        // Takes a while to answer, so the output isn't taken for echo.
        let script = "stty -echo; printf '\\033[?2004hready'; \
                      while read -r line; do sleep 0.6; printf busy; done";
        let mut codex = profile::resolve(&profile::builtin(), "codex").unwrap();
        codex.command = vec!["sh".into(), "-c".into(), script.into()];
        let engine = Engine::new(EngineConfig {
            profiles: vec![codex],
            ..EngineConfig::default()
        });
        let mut rx = engine.subscribe();
        let id = engine.spawn(SpawnRequest::profile("codex")).unwrap();
        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            text.push_str(&output_text(std::slice::from_ref(ev), id));
            text.contains("ready")
        });
        let state = || engine.panes()[0].state;
        let wait_until_working = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            while state() != AgentState::Working {
                assert!(Instant::now() < deadline, "never working");
                std::thread::sleep(Duration::from_millis(20));
                engine.tick(Instant::now());
            }
        };

        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        engine.queue(id, "one".into()).unwrap();
        engine.queue(id, "two".into()).unwrap();
        assert_eq!(queued(&engine), ["two"]);
        // Sends the Enter; the next prompt must wait for this turn.
        engine.tick(Instant::now() + Duration::from_secs(1));
        assert_eq!(state(), AgentState::Idle);
        assert_eq!(queued(&engine), ["two"]);

        wait_until_working();
        assert_eq!(queued(&engine), ["two"]);
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        assert!(queued(&engine).is_empty());
        engine.shutdown();
    }

    #[test]
    fn codex_queue_waits_out_an_approval_dialog() {
        // Waits before printing, so the output isn't taken for echo.
        let script = concat!(
            "stty -echo; printf '\\033[?2004hready'; ",
            "read -r go; sleep 0.6; printf '\\033[2J\\033[H'; cat '",
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/codex/exec.txt'; ",
            "read -r answer; sleep 0.6; printf '\\033[2J\\033[Hdone'; sleep 30",
        );
        let mut codex = profile::resolve(&profile::builtin(), "codex").unwrap();
        codex.command = vec!["sh".into(), "-c".into(), script.into()];
        let engine = Engine::new(EngineConfig {
            profiles: vec![codex],
            ..EngineConfig::default()
        });
        let mut rx = engine.subscribe();
        let id = engine.spawn(SpawnRequest::profile("codex")).unwrap();
        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            text.push_str(&output_text(std::slice::from_ref(ev), id));
            text.contains("ready")
        });
        let info = || engine.panes()[0].clone();
        let wait_until = |what: &str, done: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !done() {
                assert!(Instant::now() < deadline, "never {what}");
                std::thread::sleep(Duration::from_millis(20));
                engine.tick(Instant::now());
            }
        };
        let permission = || {
            info()
                .activity
                .is_some_and(|a| a.kind == ActivityKind::Permission)
        };

        engine.write(id, b"go\r".to_vec()).unwrap();
        wait_until("asking", &|| {
            permission() && info().state == AgentState::Waiting
        });
        engine.queue(id, "one".into()).unwrap();
        engine.queue(id, "two".into()).unwrap();
        engine.tick(Instant::now());
        assert_eq!(queued(&engine), ["one", "two"]);
        engine.hook(id, HookEvent::Waiting, None, None).unwrap();
        assert!(permission());
        assert_eq!(queued(&engine), ["one", "two"]);

        engine.write(id, b"y\r".to_vec()).unwrap();
        wait_until("delivering", &|| queued(&engine) == ["two"]);
        assert_eq!(info().activity, None);
        engine.shutdown();
    }

    #[test]
    fn queue_is_refused_cleared_and_dropped_on_exit() {
        let engine = Engine::new(EngineConfig::default());
        let shell = engine.spawn(SpawnRequest::profile("shell")).unwrap();
        assert!(matches!(
            engine.queue(shell, "x".into()),
            Err(CoreError::Queue(_))
        ));
        engine.close(shell).unwrap();

        let mut rx = engine.subscribe();
        let id = engine.spawn(sh("sleep 0.3")).unwrap();
        engine.hook(id, HookEvent::Working, None, None).unwrap();
        assert!(engine.queue(id, " ".into()).is_err());
        engine.queue(id, "x".into()).unwrap();
        engine.clear_queue(id).unwrap();
        assert!(queued(&engine).is_empty());
        engine.queue(id, "y".into()).unwrap();
        wait_for(&mut rx, |ev| {
            matches!(ev, EngineEvent::PaneUpdated(i)
                if matches!(i.state, AgentState::Exited { .. }) && i.queued.is_empty())
        });
        assert!(engine.queue(id, "z".into()).is_err());
        engine.shutdown();
    }

    fn item(id: &str, text: &str, status: TodoStatus) -> TodoItem {
        TodoItem {
            id: id.into(),
            text: text.into(),
            status,
        }
    }

    fn summary(done: u16, total: u16, current: Option<&str>) -> Option<TodoProgress> {
        Some(TodoProgress {
            done,
            total,
            current: current.map(str::to_owned),
        })
    }

    #[test]
    fn todo_ops_publish_only_changes() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        engine.hook(id, HookEvent::Working, None, None).unwrap();
        let mut rx = engine.subscribe();
        let mut apply = |op| {
            engine.todo(id, op).unwrap();
            let mut published = None;
            while let Ok(event) = rx.try_recv() {
                if let EngineEvent::PaneUpdated(info) = event {
                    published = Some(info.todos);
                }
            }
            published
        };
        let update = |id: &str, status| TodoOp::Update {
            id: id.into(),
            status,
            text: None,
        };

        let add = TodoOp::Add(item("1", "Writing tests", TodoStatus::Pending));
        assert_eq!(apply(add), Some(summary(0, 1, None)));
        let started = update("1", Some(TodoStatus::InProgress));
        assert_eq!(
            apply(started.clone()),
            Some(summary(0, 1, Some("Writing tests")))
        );
        assert_eq!(apply(started), None);
        assert_eq!(apply(update("9", Some(TodoStatus::Completed))), None);
        let done = update("1", Some(TodoStatus::Completed));
        assert_eq!(apply(done), Some(summary(1, 1, None)));
        assert_eq!(apply(TodoOp::Remove { id: "1".into() }), Some(None));
        assert!(matches!(
            engine.todo(PaneId(999), TodoOp::Replace(Vec::new())),
            Err(CoreError::NoSuchPane(_))
        ));
        engine.shutdown();
    }

    #[test]
    fn todo_list_and_text_are_capped() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let long = "x".repeat(200);
        let items = (0..150)
            .map(|n| item(&n.to_string(), &long, TodoStatus::InProgress))
            .collect();
        engine.todo(id, TodoOp::Replace(items)).unwrap();
        let extra = TodoOp::Add(item("extra", "one more", TodoStatus::Pending));
        engine.todo(id, extra).unwrap();
        let todos = engine.panes()[0].todos.clone().unwrap();
        assert_eq!(usize::from(todos.total), MAX_TODOS);
        assert_eq!(todos.current.unwrap().chars().count(), MAX_ACTIVITY_CHARS);
        engine.shutdown();
    }

    #[test]
    fn todo_list_is_cleared_by_a_new_conversation_only() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let report = |event, session: &str| {
            engine.hook(id, event, Some(session.into()), None).unwrap();
        };
        report(HookEvent::Working, "abc");
        let add = TodoOp::Add(item("1", "Writing tests", TodoStatus::Pending));
        engine.todo(id, add).unwrap();

        // Same conversation, another state.
        report(HookEvent::Idle, "abc");
        assert_eq!(engine.panes()[0].todos, summary(0, 1, None));
        report(HookEvent::Idle, "def");
        assert_eq!(engine.panes()[0].todos, None);
        // The items are gone too, not only the summary.
        let other = TodoOp::Add(item("2", "Other", TodoStatus::Pending));
        engine.todo(id, other).unwrap();
        assert_eq!(engine.panes()[0].todos, summary(0, 1, None));
        engine.shutdown();
    }

    #[test]
    fn todo_list_is_cleared_when_the_pane_exits() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(sh("read line")).unwrap();
        let add = TodoOp::Add(item("1", "Writing tests", TodoStatus::Pending));
        engine.todo(id, add).unwrap();
        engine.write(id, b"\n".to_vec()).unwrap();
        wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
        );
        assert_eq!(engine.panes()[0].todos, None);
        engine.shutdown();
    }

    #[test]
    fn transcript_publishes_once_per_change() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        engine.hook(id, HookEvent::Working, None, None).unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut rx = engine.subscribe();
        let mut poll = |text: &str| {
            std::fs::write(file.path(), text).unwrap();
            engine.transcript(id, file.path()).unwrap();
            let mut published = Vec::new();
            while let Ok(event) = rx.try_recv() {
                if let EngineEvent::PaneUpdated(info) = event
                    && let Some(usage) = info.usage
                {
                    published.push(usage.output);
                }
            }
            published
        };
        let reply = |id: &str| {
            format!(
                r#"{{"type":"assistant","message":{{"id":"{id}","usage":{{"input_tokens":100,"output_tokens":10}}}}}}"#
            ) + "\n"
        };

        assert_eq!(poll(&reply("a")), [10]);
        assert!(poll(&reply("a")).is_empty());
        assert_eq!(poll(&(reply("a") + &reply("b"))), [20]);
        engine.shutdown();
    }

    #[test]
    fn transcript_usage_is_cleared_by_a_new_conversation() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let report = |event, session: &str| {
            engine.hook(id, event, Some(session.into()), None).unwrap();
        };
        let file = tempfile::NamedTempFile::new().unwrap();
        let line = r#"{"type":"assistant","message":{"id":"a","usage":{"input_tokens":100,"output_tokens":10}}}"#;
        std::fs::write(file.path(), format!("{line}\n")).unwrap();

        report(HookEvent::Working, "abc");
        engine.transcript(id, file.path()).unwrap();
        report(HookEvent::Idle, "abc");
        assert!(engine.panes()[0].usage.is_some());
        report(HookEvent::Idle, "def");
        assert_eq!(engine.panes()[0].usage, None);
        // The reader is gone too: the same file is read from the start.
        engine.transcript(id, file.path()).unwrap();
        assert!(engine.panes()[0].usage.is_some());
        engine.shutdown();
    }

    #[test]
    fn catch_up_reads_the_transcript_even_after_exit() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = Engine::new(EngineConfig::default());
        let mut req = sh("read line");
        req.cwd = Some(tmp.path().to_string_lossy().into_owned());
        let id = engine.spawn(req).unwrap();
        assert!(matches!(
            engine.catch_up(id),
            Err(CoreError::NoConversation)
        ));

        let transcript = tmp.path().join("t.jsonl");
        let edit = serde_json::json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "name": "Edit", "input": {"file_path": tmp.path().join("a.rs")}},
        ]}});
        std::fs::write(&transcript, format!("{edit}\n")).unwrap();
        engine.transcript(id, &transcript).unwrap();
        assert_eq!(engine.catch_up(id).unwrap().files, ["a.rs"]);

        let mut rx = engine.subscribe();
        engine.write(id, b"\n".to_vec()).unwrap();
        wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
        );
        assert_eq!(engine.catch_up(id).unwrap().files, ["a.rs"]);
        engine.shutdown();
    }

    #[test]
    fn catch_up_forgets_the_transcript_of_an_earlier_conversation() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let report = |session: &str| {
            engine
                .hook(id, HookEvent::Working, Some(session.into()), None)
                .unwrap();
        };
        let file = tempfile::NamedTempFile::new().unwrap();
        report("abc");
        engine.transcript(id, file.path()).unwrap();
        report("abc");
        assert!(engine.catch_up(id).is_ok());
        report("def");
        assert!(matches!(
            engine.catch_up(id),
            Err(CoreError::NoConversation)
        ));
        engine.shutdown();
    }

    #[test]
    fn a_reported_context_window_replaces_the_guess() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let window = || engine.panes()[0].usage.as_ref().and_then(|u| u.window);
        let file = tempfile::NamedTempFile::new().unwrap();
        let line = r#"{"type":"assistant","message":{"id":"a","model":"claude-opus-5-5","usage":{"input_tokens":100,"output_tokens":10}}}"#;
        std::fs::write(file.path(), format!("{line}\n")).unwrap();

        engine
            .hook(id, HookEvent::Working, Some("abc".into()), None)
            .unwrap();
        engine.transcript(id, file.path()).unwrap();
        assert_eq!(window(), Some(1_000_000));
        engine.context_window(id, Some(400_000), None).unwrap();
        assert_eq!(window(), Some(400_000));
        // A size of 0 says nothing.
        engine.context_window(id, Some(0), None).unwrap();
        assert_eq!(window(), Some(400_000));
        // The percentage is published with it.
        engine.context_window(id, None, Some(15)).unwrap();
        let usage = engine.panes()[0].usage.clone().unwrap();
        assert_eq!(
            (usage.window, usage.used_percent),
            (Some(400_000), Some(15))
        );

        // A new conversation in the same agent keeps the window.
        engine
            .hook(id, HookEvent::Idle, Some("def".into()), None)
            .unwrap();
        assert_eq!(engine.panes()[0].usage, None);
        engine.transcript(id, file.path()).unwrap();
        assert_eq!(window(), Some(400_000));
        assert!(
            engine
                .context_window(PaneId(999), Some(400_000), None)
                .is_err()
        );
        engine.shutdown();
    }

    #[test]
    fn transcript_usage_is_cleared_when_the_pane_exits() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(sh("read line")).unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        let line = r#"{"type":"assistant","message":{"id":"a","usage":{"input_tokens":100,"output_tokens":10}}}"#;
        std::fs::write(file.path(), format!("{line}\n")).unwrap();
        engine.transcript(id, file.path()).unwrap();
        assert!(engine.panes()[0].usage.is_some());
        engine.write(id, b"\n".to_vec()).unwrap();
        wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
        );
        assert_eq!(engine.panes()[0].usage, None);
        engine.transcript(id, file.path()).unwrap();
        assert_eq!(engine.panes()[0].usage, None);
        // The reader has forgotten what it read.
        let pane = engine.pane(id).unwrap();
        let reader = format!("{:?}", lock(&pane.usage));
        assert_eq!(reader, format!("{:?}", UsageReader::default()));
        engine.shutdown();
    }

    #[test]
    fn a_slow_transcript_holds_up_only_its_own_pane() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let slow = engine.spawn(sh("exit 0")).unwrap();
        let other = engine.spawn(sh("sleep 5")).unwrap();
        wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
        );
        let file = tempfile::NamedTempFile::new().unwrap();
        let line = r#"{"type":"assistant","message":{"id":"a","usage":{"input_tokens":100,"output_tokens":10}}}"#;
        std::fs::write(file.path(), format!("{line}\n")).unwrap();

        // As if its transcript were being read.
        let pane = engine.pane(slow).unwrap();
        let reading = lock(&pane.usage);
        let (tx, done) = std::sync::mpsc::channel();
        let worker = engine.clone();
        std::thread::spawn(move || {
            worker.transcript(other, file.path()).unwrap();
            worker.tick(Instant::now());
            worker.close(slow).unwrap();
            tx.send(()).unwrap();
        });
        done.recv_timeout(Duration::from_secs(5))
            .expect("waited for the other pane's transcript");
        drop(reading);
        assert!(engine.panes()[0].usage.is_some());
        engine.shutdown();
    }

    fn start(id: &str) -> SubagentOp {
        SubagentOp::Start {
            id: id.into(),
            kind: "Explore".into(),
            text: "find hooks".into(),
        }
    }

    fn subagent_ids(engine: &Engine) -> Vec<String> {
        let subs = engine.panes().remove(0).subagents;
        subs.into_iter().map(|s| s.id).collect()
    }

    #[test]
    fn subagent_ops_publish_only_changes() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        engine.hook(id, HookEvent::Working, None, None).unwrap();
        let mut rx = engine.subscribe();
        let mut apply = |op| {
            engine.subagent(id, op).unwrap();
            let mut published = false;
            while let Ok(event) = rx.try_recv() {
                published |= matches!(event, EngineEvent::PaneUpdated(_));
            }
            published
        };
        let rename = SubagentOp::Rename {
            id: "t1".into(),
            to: "a1".into(),
        };
        let stop = SubagentOp::Stop { id: "a1".into() };
        let retain = SubagentOp::Retain {
            ids: vec!["t2".into(), "unknown".into()],
        };

        assert!(apply(start("t1")));
        assert!(!apply(start("t1")));
        assert!(apply(start("t2")));
        assert!(apply(rename.clone()));
        assert!(!apply(rename));
        assert_eq!(subagent_ids(&engine), ["a1", "t2"]);
        assert!(apply(stop.clone()));
        assert!(!apply(stop));
        assert!(apply(start("t3")));
        assert!(apply(retain.clone()));
        assert!(!apply(retain));
        assert_eq!(subagent_ids(&engine), ["t2"]);
        engine.shutdown();
    }

    #[test]
    fn subagent_list_is_capped() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        for n in 0..=MAX_SUBAGENTS {
            engine.subagent(id, start(&n.to_string())).unwrap();
        }
        assert_eq!(subagent_ids(&engine).len(), MAX_SUBAGENTS);
        engine.shutdown();
    }

    #[test]
    fn subagent_list_is_cleared_by_a_new_conversation_only() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let hook = |session: &str| {
            let session = Some(session.into());
            engine.hook(id, HookEvent::Working, session, None).unwrap();
        };
        hook("one");
        engine.subagent(id, start("t1")).unwrap();
        hook("one");
        assert_eq!(subagent_ids(&engine), ["t1"]);
        hook("two");
        assert!(subagent_ids(&engine).is_empty());
        engine.shutdown();
    }

    #[test]
    fn subagent_list_is_cleared_when_the_pane_exits() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(sh("read line")).unwrap();
        engine.subagent(id, start("t1")).unwrap();
        engine.write(id, b"\n".to_vec()).unwrap();
        wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
        );
        assert!(subagent_ids(&engine).is_empty());
        engine.shutdown();
    }

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn in_worktree(repo: &std::path::Path, script: &str) -> SpawnRequest {
        SpawnRequest {
            cwd: Some(repo.to_string_lossy().into_owned()),
            worktree: true,
            ..sh(script)
        }
    }

    #[test]
    fn worktree_pane_runs_in_its_own_checkout_and_is_removed_on_close() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();

        let id = engine.spawn(in_worktree(repo.path(), "pwd; sleep 5"))?;

        let info = engine.panes().remove(0);
        assert_eq!(info.branch.as_deref(), Some("octo/test"));
        let cwd = PathBuf::from(info.cwd.ok_or("no cwd")?);
        assert!(cwd.ends_with(".octo/worktrees/test"));
        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            if let EngineEvent::Output { data, .. } = ev {
                text.push_str(&String::from_utf8_lossy(data));
            }
            text.contains(".octo/worktrees/test")
        });

        assert_eq!(engine.close(id)?, None);
        assert!(!cwd.exists());
        Ok(())
    }

    #[test]
    fn close_reports_what_it_kept() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());

        let dirty = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let path = engine.panes()[0].cwd.clone().ok_or("no cwd")?;
        std::fs::write(PathBuf::from(&path).join("notes.txt"), "work")?;
        assert_eq!(
            engine.close(dirty)?,
            Some(format!("kept worktree {path} (uncommitted changes)"))
        );

        let committed = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let path = engine.panes()[0].cwd.clone().ok_or("no cwd")?;
        crate::worktree::tests::run(
            path.as_ref(),
            &["commit", "--quiet", "--allow-empty", "-m", "work"],
        )?;
        assert_eq!(
            engine.close(committed)?,
            Some("kept branch octo/test-2 (has commits)".to_string())
        );
        Ok(())
    }

    #[test]
    fn shutdown_leaves_worktrees_in_place() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        engine.spawn(in_worktree(repo.path(), "sleep 5"))?;

        engine.shutdown();

        assert!(engine.panes().is_empty());
        assert!(repo.path().join(".octo/worktrees/test").exists());
        Ok(())
    }

    #[test]
    fn failed_spawn_removes_the_worktree() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        let req = SpawnRequest {
            command: vec!["/nonexistent/program".into()],
            ..in_worktree(repo.path(), "")
        };

        assert!(matches!(engine.spawn(req), Err(CoreError::Pty(_))));

        assert!(!repo.path().join(".octo/worktrees/test").exists());
        let branches = crate::worktree::tests::run(repo.path(), &["branch", "--list", "octo/*"])?;
        assert_eq!(branches, "");
        Ok(())
    }

    /// A repository whose checkouts take until the file `go` appears next to
    /// `started`, which says that one has begun.
    fn slow_repo() -> Result<(tempfile::TempDir, PathBuf, PathBuf), Box<dyn std::error::Error>> {
        use std::os::unix::fs::PermissionsExt;
        let repo = crate::worktree::tests::repo()?;
        let git_dir = repo.path().join(".git");
        let (started, go) = (git_dir.join("started"), git_dir.join("go"));
        let hook = git_dir.join("hooks/post-checkout");
        std::fs::create_dir_all(git_dir.join("hooks"))?;
        let script = format!(
            "#!/bin/sh\ntouch '{}'\nn=0\n\
             while [ ! -e '{}' ] && [ $n -lt 1000 ]; do sleep 0.01; n=$((n + 1)); done\n",
            started.display(),
            go.display()
        );
        std::fs::write(&hook, script)?;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))?;
        Ok((repo, started, go))
    }

    fn wait_for_file(path: &Path) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !path.exists() {
            assert!(Instant::now() < deadline, "no {}", path.display());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_slow_checkout_does_not_lock_the_workspaces() -> TestResult {
        let (repo, started, go) = slow_repo()?;
        let engine = Engine::new(EngineConfig::default());
        let spawning = {
            let (engine, req) = (engine.clone(), in_worktree(repo.path(), "sleep 5"));
            std::thread::spawn(move || engine.spawn(req))
        };
        wait_for_file(&started);

        let (tx, rx) = std::sync::mpsc::channel();
        let other = engine.clone();
        std::thread::spawn(move || {
            other.create_workspace(None, None);
            tx.send((other.workspaces().len(), other.spawn(sh("sleep 5"))))
        });
        let (workspaces, spawned) = rx.recv_timeout(Duration::from_secs(5))?;
        assert_eq!(workspaces, 2);
        spawned?;
        assert!(!spawning.is_finished());

        std::fs::write(&go, "")?;
        spawning.join().unwrap()?;
        assert_eq!(engine.panes().len(), 2);
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn a_workspace_closed_during_the_checkout_leaves_nothing_behind() -> TestResult {
        let (repo, started, go) = slow_repo()?;
        let engine = Engine::new(EngineConfig::default());
        let workspace = engine.create_workspace(None, None);
        let spawning = {
            let engine = engine.clone();
            let req = SpawnRequest {
                workspace: Some(workspace),
                ..in_worktree(repo.path(), "sleep 5")
            };
            std::thread::spawn(move || engine.spawn(req))
        };
        wait_for_file(&started);
        engine.close_workspace(workspace)?;
        std::fs::write(&go, "")?;

        let result = spawning.join().unwrap();
        assert!(matches!(result, Err(CoreError::NoSuchWorkspace(_))));
        assert!(engine.panes().is_empty());
        assert!(!repo.path().join(".octo/worktrees/test").exists());
        let branches = crate::worktree::tests::run(repo.path(), &["branch", "--list", "octo/*"])?;
        assert_eq!(branches, "");
        Ok(())
    }

    #[test]
    fn worktree_outside_a_repository_is_an_error() -> TestResult {
        let dir = tempfile::tempdir()?;
        let engine = Engine::new(EngineConfig::default());

        let result = engine.spawn(in_worktree(dir.path(), "sleep 5"));

        assert!(matches!(result, Err(CoreError::Worktree(_))));
        assert!(engine.panes().is_empty());
        Ok(())
    }

    #[test]
    fn refresh_changes_reports_each_change_once() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
        engine.refresh_changes();
        std::fs::write(path.join("new.txt"), "work")?;
        let mut rx = engine.subscribe();

        engine.refresh_changes();
        engine.refresh_changes();

        // Nothing ticks the engine here, so only the stat can cause updates.
        assert!(matches!(
            rx.try_recv(),
            Ok(EngineEvent::PaneUpdated(info)) if info.changes.map(|c| c.files) == Some(1)
        ));
        assert!(rx.try_recv().is_err());
        assert_eq!(engine.panes()[0].changes.map(|c| c.files), Some(1));
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn a_quiet_worktree_is_left_alone_until_something_moves() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        engine.spawn(in_worktree(repo.path(), "sleep 30"))?;
        let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
        let files = || engine.panes()[0].changes.map(|c| c.files);
        let behind = || engine.panes()[0].base.as_ref().map(|b| b.behind);
        let start = Instant::now();
        let at = |secs| engine.refresh_changes_at(start + Duration::from_secs(secs));
        at(0);
        assert_eq!((files(), behind()), (Some(0), Some(0)));

        // Settled, so a change without a sign of work waits its turn.
        at(12);
        at(14);
        std::fs::write(path.join("new.txt"), "work")?;
        at(24);
        assert_eq!(files(), Some(0));
        at(45);
        assert_eq!(files(), Some(1));

        // The base branch moving is seen at once.
        at(60);
        crate::worktree::tests::run(
            repo.path(),
            &["commit", "-q", "--allow-empty", "-m", "base"],
        )?;
        at(62);
        assert_eq!(behind(), Some(1));
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn refresh_changes_lists_changed_files() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
        std::fs::write(path.join("new.txt"), "work")?;
        engine.refresh_changes();
        let mut rx = engine.subscribe();

        // Same size of change, so only the list differs.
        std::fs::rename(path.join("new.txt"), path.join("other.txt"))?;
        engine.refresh_changes();
        engine.refresh_changes();

        assert!(matches!(
            rx.try_recv(),
            Ok(EngineEvent::PaneUpdated(info)) if info.changed_files == ["other.txt"]
        ));
        assert!(rx.try_recv().is_err());
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn touch_is_published_relative_to_the_worktree() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let cwd = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
        let mut rx = engine.subscribe();

        engine.touch(id, &cwd.join("src/new.rs").to_string_lossy())?;

        assert!(matches!(
            rx.try_recv(),
            Ok(EngineEvent::PaneUpdated(info))
                if info.touched.len() == 1 && info.touched[0].path == "src/new.rs"
        ));
        assert!(matches!(
            engine.touch(PaneId(999), "a"),
            Err(CoreError::NoSuchPane(_))
        ));
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn refresh_changes_reports_overlaps_between_worktrees() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        let a = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let b = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        for info in engine.panes() {
            let path = PathBuf::from(info.cwd.ok_or("no cwd")?);
            std::fs::write(path.join("new.txt"), "work")?;
        }
        let overlaps = |id: PaneId| -> Result<Vec<Overlap>, CoreError> {
            Ok(lock(&engine.pane(id)?.state).info.overlaps.clone())
        };
        let with = |pane| Overlap {
            pane,
            files: vec!["new.txt".into()],
            total: 1,
        };
        engine.refresh_changes();
        assert_eq!(overlaps(a)?, [with(b)]);
        assert_eq!(overlaps(b)?, [with(a)]);

        // Nothing changed, so nothing is published.
        let mut rx = engine.subscribe();
        engine.refresh_changes();
        assert!(rx.try_recv().is_err());

        lock(&engine.pane(b)?.state).info.pr_status = Some(PrStatus {
            state: PrState::Merged,
            checks: PrChecks::None,
            changes_requested: false,
            approved: false,
        });
        engine.refresh_changes();
        assert_eq!(overlaps(a)?, []);
        assert_eq!(overlaps(b)?, []);

        lock(&engine.pane(b)?.state).info.pr_status = None;
        engine.refresh_changes();
        assert_eq!(overlaps(a)?, [with(b)]);
        engine.close(b)?;
        engine.refresh_changes();
        assert_eq!(overlaps(a)?, []);
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn merge_commits_the_work_and_closes_the_pane() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);

        // A refused merge leaves the pane alone.
        assert!(matches!(engine.merge(id), Err(CoreError::Worktree(_))));
        assert_eq!(engine.panes().len(), 1);

        std::fs::write(path.join("new.txt"), "work")?;
        assert!(engine.diff(id)?.0.contains("+++ b/new.txt"));
        let notice = engine.merge(id)?;

        assert!(notice.starts_with("merged octo/test into "), "{notice}");
        assert!(engine.panes().is_empty());
        assert!(repo.path().join("new.txt").exists());
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn update_brings_the_base_in_and_reports_conflicts() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let commit = |name: &str, content: &str| -> TestResult {
            std::fs::write(repo.path().join(name), content)?;
            crate::worktree::tests::run(repo.path(), &["add", name])?;
            crate::worktree::tests::run(repo.path(), &["commit", "--quiet", "-m", name])?;
            Ok(())
        };
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
        let base = || engine.panes()[0].base.clone().ok_or("not measured");
        assert!(engine.update(id)?.contains(" is up to date with "));

        commit("base.txt", "base")?;
        engine.refresh_changes();
        assert_eq!(base()?.behind, 1);
        engine.hook(id, HookEvent::Working, None, None)?;
        assert!(matches!(
            engine.update(id),
            Err(CoreError::Worktree(m)) if m == "the agent is working"
        ));
        assert!(!path.join("base.txt").exists());
        engine.hook(id, HookEvent::Idle, None, None)?;

        let notice = engine.update(id)?;
        assert!(notice.starts_with("merged 1 commit from "), "{notice}");
        assert!(path.join("base.txt").exists());
        assert_eq!(base()?.behind, 0);

        std::fs::write(path.join("a.txt"), "theirs\n")?;
        commit("a.txt", "ours\n")?;
        for result in [engine.merge(id), engine.update(id)] {
            assert!(
                matches!(result, Err(CoreError::Conflict { ref files }) if files == &["a.txt"]),
                "{result:?}"
            );
        }
        assert_eq!(base()?.conflicts, ["a.txt"]);
        assert!(!engine.panes()[0].state.is_exited());
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn update_refuses_an_exited_pane() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(in_worktree(repo.path(), "exit 0"))?;
        wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
        );

        assert!(matches!(
            engine.update(id),
            Err(CoreError::Worktree(m)) if m == "the pane has exited"
        ));
        Ok(())
    }

    #[test]
    fn open_pr_opens_one_and_then_pushes_to_it() -> TestResult {
        let f = crate::pr::tests::Fixture::new()?;
        crate::worktree::tests::run(
            f.repo.path(),
            &["commit", "--quiet", "--allow-empty", "-m", "local"],
        )?;
        let config = || EngineConfig {
            gh: f.gh(),
            ..EngineConfig::default()
        };
        let engine = Engine::new(config());
        let id = engine.spawn(in_worktree(f.repo.path(), "sleep 5"))?;
        let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
        std::fs::write(path.join("one.txt"), "one\n")?;

        assert_eq!(
            engine.open_pr(id, Some("Title"))?,
            format!(
                "opened PR #7: https://github.com/o/r/pull/7 (includes 1 unpushed commit of {})",
                f.base
            )
        );
        let pr = engine.panes()[0].pr.clone().ok_or("no pr")?;
        assert_eq!((pr.number, pr.branch.as_str()), (7, "octo/test"));

        std::fs::write(path.join("two.txt"), "two\n")?;
        let notice = engine.open_pr(id, None)?;
        assert!(notice.starts_with("pushed to PR #7: "), "{notice}");
        let head = crate::worktree::tests::run(&path, &["rev-parse", "HEAD"])?;
        assert_eq!(f.remote_tip("octo/test")?, head);

        // Saved, and restored with the pane.
        let (_, saved) = engine.saved();
        engine.shutdown();
        let engine = Engine::new(config());
        let id = engine.restore(&saved[0], WorkspaceId(1))?;
        assert_eq!(engine.panes()[0].pr, Some(pr));

        f.set("state", "MERGED")?;
        assert!(matches!(
            engine.open_pr(id, None),
            Err(CoreError::Worktree(m)) if m.starts_with("PR #7 is no longer open")
        ));
        assert_eq!(engine.panes()[0].pr, None);
        assert_eq!(engine.saved().1[0].pr, None);
        engine.shutdown();
        Ok(())
    }

    /// An engine whose `gh` is the fixture's, with a `fake` agent that prints
    /// its arguments.
    fn issue_engine(f: &crate::pr::tests::Fixture) -> Engine {
        let mut profiles = profile::builtin();
        let script = "echo \"args:$*\"; sleep 5";
        profiles.push(AgentProfile {
            name: "fake".into(),
            command: ["sh", "-c", script, "sh"].map(String::from).to_vec(),
            hooks: AgentHooks::None,
            env: Vec::new(),
            prompt: PromptMode::Argument,
        });
        Engine::new(EngineConfig {
            gh: f.gh(),
            profiles,
            ..EngineConfig::default()
        })
    }

    fn from_issue(repo: &Path, profile: &str) -> SpawnRequest {
        SpawnRequest {
            cwd: Some(repo.to_string_lossy().into_owned()),
            issue: Some(142),
            prompt: Some("only the CLI".into()),
            ..SpawnRequest::profile(profile)
        }
    }

    const ISSUE: &str = r#"{"number":142,"title":"Fix login","body":"It breaks",
        "url":"https://github.com/o/r/issues/142","comments":[]}"#;

    #[test]
    fn spawn_from_issue_prompts_the_agent_and_remembers_the_issue() -> TestResult {
        let f = crate::pr::tests::Fixture::new()?;
        f.set("issue", ISSUE)?;
        let engine = issue_engine(&f);
        let mut rx = engine.subscribe();

        engine.spawn(from_issue(f.repo.path(), "fake"))?;
        wait_for_output(&mut rx, "only the CLI");
        let pane = engine.panes()[0].clone();
        assert_eq!(pane.name, "issue-142-fix-login");
        assert_eq!(pane.branch.as_deref(), Some("octo/issue-142-fix-login"));
        assert_eq!(pane.issue, Some(142));

        let saved = engine.saved().1;
        assert_eq!(saved[0].issue, Some(142));
        engine.shutdown();
        let engine = issue_engine(&f);
        engine.restore(&saved[0], WorkspaceId(1))?;
        assert_eq!(engine.panes()[0].issue, Some(142));
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn spawn_from_issue_creates_nothing_when_it_fails() -> TestResult {
        let f = crate::pr::tests::Fixture::new()?;
        let engine = issue_engine(&f);
        // `gh` has no such issue.
        assert!(engine.spawn(from_issue(f.repo.path(), "fake")).is_err());

        f.set("issue", ISSUE)?;
        // Its lines would run as commands.
        assert!(matches!(
            engine.spawn(from_issue(f.repo.path(), "shell")),
            Err(CoreError::Issue(_))
        ));
        assert!(engine.panes().is_empty());
        assert!(!f.repo.path().join(".octo").exists());
        Ok(())
    }

    #[test]
    fn open_pr_closes_the_issue_it_was_started_from() -> TestResult {
        let f = crate::pr::tests::Fixture::new()?;
        f.set("issue", ISSUE)?;
        let engine = issue_engine(&f);
        let mut rx = engine.subscribe();
        let id = engine.spawn(from_issue(f.repo.path(), "fake"))?;
        wait_for_output(&mut rx, "only the CLI");
        let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
        std::fs::write(path.join("one.txt"), "one\n")?;
        engine.hook(id, HookEvent::Idle, None, None)?;

        engine.open_pr(id, Some("Title"))?;
        let body = std::fs::read_to_string(f.gh_dir.path().join("body"))?;
        assert!(body.ends_with("\nCloses #142\n"), "{body}");
        engine.shutdown();
        Ok(())
    }

    fn pr_checks(engine: &Engine) -> Option<octo_protocol::PrChecks> {
        engine.panes()[0].pr_status.map(|status| status.checks)
    }

    #[test]
    fn refresh_prs_publishes_changes_and_stops_at_merged() -> TestResult {
        use octo_protocol::PrChecks;

        let f = crate::pr::tests::Fixture::new()?;
        let engine = Engine::new(EngineConfig {
            gh: f.gh(),
            ..EngineConfig::default()
        });
        let id = engine.spawn(in_worktree(f.repo.path(), "sleep 5"))?;
        let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
        std::fs::write(path.join("one.txt"), "one\n")?;
        let answer = |state, checks| crate::pr::tests::graphql(state, "abc", "", checks);
        let failed = r#"{"state":"FAILURE"}"#;
        // Without a pull request there is nothing to ask.
        f.set("graphql", &answer("OPEN", failed))?;
        engine.refresh_prs();
        assert_eq!(pr_checks(&engine), None);
        engine.open_pr(id, Some("Title"))?;
        let mut rx = engine.subscribe();
        let mut published = move || {
            std::iter::from_fn(|| rx.try_recv().ok())
                .filter(|ev| matches!(ev, EngineEvent::PaneUpdated(_)))
                .count()
        };

        engine.refresh_prs();
        engine.refresh_prs();
        assert_eq!(published(), 1);
        assert_eq!(pr_checks(&engine), Some(PrChecks::Failing));

        // A failed poll keeps the old status.
        f.set("graphql", "not json")?;
        engine.refresh_prs();
        assert_eq!(pr_checks(&engine), Some(PrChecks::Failing));

        // A push outdates it.
        engine.open_pr(id, None)?;
        assert_eq!(pr_checks(&engine), None);

        f.set("graphql", &answer("MERGED", ""))?;
        engine.refresh_prs();
        f.set("graphql", &answer("OPEN", failed))?;
        engine.refresh_prs();
        assert_eq!(pr_checks(&engine), Some(PrChecks::None));
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn refresh_prs_drops_an_answer_older_than_a_push() -> TestResult {
        let f = crate::pr::tests::Fixture::new()?;
        let engine = Engine::new(EngineConfig {
            gh: f.gh(),
            ..EngineConfig::default()
        });
        let id = engine.spawn(in_worktree(f.repo.path(), "sleep 5"))?;
        let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
        std::fs::write(path.join("one.txt"), "one\n")?;
        engine.open_pr(id, Some("Title"))?;
        // The stand-in blocks on the pipe until the answer is written.
        let pipe = f.gh_dir.path().join("graphql");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&pipe)
                .status()?
                .success()
        );

        std::thread::scope(|scope| -> TestResult {
            scope.spawn(|| engine.refresh_prs());
            // Opens only once `gh` is reading.
            let mut answer = std::fs::OpenOptions::new().write(true).open(&pipe)?;
            let pushed = engine.open_pr(id, None);
            let old = crate::pr::tests::graphql("OPEN", "abc", "", "");
            std::io::Write::write_all(&mut answer, old.as_bytes())?;
            pushed?;
            Ok(())
        })?;

        assert_eq!(engine.panes()[0].pr_status, None);
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn clean_up_pr_removes_only_what_was_merged() -> TestResult {
        use crate::worktree::tests::run;

        let f = crate::pr::tests::Fixture::new()?;
        let engine = Engine::new(EngineConfig {
            gh: f.gh(),
            ..EngineConfig::default()
        });
        let id = engine.spawn(in_worktree(f.repo.path(), "sleep 5"))?;
        let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
        let refused = || match engine.clean_up_pr(id) {
            Err(CoreError::Worktree(m)) => m,
            other => format!("{other:?}"),
        };
        let answer = |state, head: &str| crate::pr::tests::graphql(state, head, "", "");
        assert_eq!(refused(), "pane has no pull request");

        std::fs::write(path.join("one.txt"), "one\n")?;
        engine.open_pr(id, Some("Title"))?;
        let pushed = run(&path, &["rev-parse", "HEAD"])?;
        f.set("graphql", &answer("OPEN", &pushed))?;
        assert_eq!(refused(), "PR #7 is not merged");

        f.set("graphql", &answer("MERGED", &pushed))?;
        engine.hook(id, HookEvent::Working, None, None)?;
        assert_eq!(refused(), "the agent is working");
        engine.hook(id, HookEvent::Idle, None, None)?;

        std::fs::write(path.join("two.txt"), "two\n")?;
        assert_eq!(refused(), "the worktree has uncommitted changes");
        run(&path, &["add", "two.txt"])?;
        run(&path, &["commit", "--quiet", "-m", "two"])?;
        assert_eq!(refused(), "the worktree has commits that PR #7 doesn't");
        f.set("graphql", &answer("MERGED", &"0".repeat(40)))?;
        assert_eq!(refused(), "the worktree has commits that PR #7 doesn't");
        run(&path, &["reset", "--quiet", "--hard", &pushed])?;

        f.set("graphql", &answer("MERGED", &pushed))?;
        assert_eq!(
            engine.clean_up_pr(id)?,
            "removed octo/test after PR #7 was merged"
        );
        assert!(engine.panes().is_empty());
        assert!(!path.exists());
        assert_eq!(run(f.repo.path(), &["branch", "--list", "octo/test"])?, "");
        Ok(())
    }

    #[test]
    fn open_pr_refuses_and_can_be_retried() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let refused = |title| match engine.open_pr(id, title) {
            Err(CoreError::Worktree(m)) => m,
            other => format!("{other:?}"),
        };

        assert_eq!(refused(None), "a pull request needs a title");
        assert_eq!(refused(Some("  ")), "a pull request needs a title");
        engine.hook(id, HookEvent::Working, None, None)?;
        assert_eq!(refused(Some("t")), "the agent is working");
        engine.hook(id, HookEvent::Idle, None, None)?;
        {
            let _first = Publishing::start(&engine.inner.publishing, id).ok_or("taken")?;
            assert_eq!(refused(Some("t")), "already pushing this pane");
            assert_eq!(refused(Some("t")), "already pushing this pane");
        }
        // Every refusal above let go of the pane.
        assert!(refused(Some("t")).contains("has no remote"));
        assert!(refused(Some("t")).contains("has no remote"));
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn discard_deletes_the_work_and_closes_the_pane() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
        std::fs::write(path.join("new.txt"), "work")?;

        assert_eq!(engine.discard(id)?, "discarded octo/test");

        assert!(engine.panes().is_empty());
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn review_needs_a_worktree() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        for result in [
            engine.diff(id).map(drop),
            engine.merge(id).map(drop),
            engine.discard(id).map(drop),
        ] {
            assert!(matches!(result, Err(CoreError::Worktree(m)) if m == "pane has no worktree"));
        }
        assert_eq!(engine.panes().len(), 1);
        engine.shutdown();
    }

    #[test]
    fn restore_brings_a_worktree_pane_back() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        engine.hook(id, HookEvent::Idle, Some("abc".into()), None)?;
        let before = engine.panes().remove(0);
        assert!(!before.restored);
        let (_, saved) = engine.saved();
        engine.shutdown();

        let engine = Engine::new(EngineConfig::default());
        engine.restore(&saved[0], WorkspaceId(1))?;

        let after = engine.panes().remove(0);
        assert!(after.restored);
        assert_eq!(
            (after.name, after.cwd, after.branch, after.command),
            (before.name, before.cwd, before.branch, before.command)
        );
        // Saving again loses nothing, including the conversation id.
        assert_eq!(engine.saved().1, saved);
        engine.shutdown();
        Ok(())
    }

    /// A saved `claude` pane that runs `script` as its `claude` program.
    fn saved_claude(dir: &Path, script: &str) -> Result<SavedPane, std::io::Error> {
        use std::os::unix::fs::PermissionsExt;
        let program = dir.join("claude");
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n"))?;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
        Ok(SavedPane {
            name: "claude".into(),
            profile: "claude".into(),
            command: vec![program.to_string_lossy().into_owned()],
            cwd: None,
            worktree: None,
            agent_session: Some("abc".into()),
            workspace: 0,
            pr: None,
            issue: None,
            pinned: false,
        })
    }

    #[test]
    fn restore_resumes_the_conversation() -> TestResult {
        let dir = tempfile::tempdir()?;
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();

        engine.restore(
            &saved_claude(dir.path(), "echo \"args:$*\"; sleep 5")?,
            WorkspaceId(1),
        )?;

        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            if let EngineEvent::Output { data, .. } = ev {
                text.push_str(&String::from_utf8_lossy(data));
            }
            text.contains("args:--resume abc")
        });
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn failed_resume_restarts_in_place() -> TestResult {
        let dir = tempfile::tempdir()?;
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let script = "[ \"$1\" = --resume ] && exit 1; echo fresh; sleep 5";

        let first = engine.restore(&saved_claude(dir.path(), script)?, WorkspaceId(1))?;

        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            if let EngineEvent::Output { data, .. } = ev {
                text.push_str(&String::from_utf8_lossy(data));
            }
            text.contains("fresh")
        });
        let panes = engine.panes();
        assert_eq!(panes.len(), 1);
        assert_eq!(panes[0].id, first);
        assert!(panes[0].restored);
        assert_eq!(engine.saved().1[0].agent_session, None);
        engine.shutdown();
        Ok(())
    }

    fn wait_for_exit(rx: &mut broadcast::Receiver<EngineEvent>) -> Vec<EngineEvent> {
        wait_for(
            rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
        )
    }

    fn wait_for_output(rx: &mut broadcast::Receiver<EngineEvent>, wanted: &str) {
        let mut text = String::new();
        wait_for(rx, |ev| {
            if let EngineEvent::Output { data, .. } = ev {
                text.push_str(&String::from_utf8_lossy(data));
            }
            text.contains(wanted)
        });
    }

    #[test]
    fn restart_keeps_id_name_and_worktree() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(in_worktree(repo.path(), "exit 3"))?;
        wait_for_exit(&mut rx);
        engine.rename_pane(id, "mine".into())?;
        let before = engine.panes().remove(0);
        while rx.try_recv().is_ok() {}

        engine.restart(id, false)?;

        let events = wait_for_exit(&mut rx);
        assert!(
            !events
                .iter()
                .any(|ev| matches!(ev, EngineEvent::PaneRemoved(_)))
        );
        assert!(matches!(&events[0], EngineEvent::PaneAdded(info) if info.id == id));
        let after = engine.panes().remove(0);
        assert_eq!(
            (after.id, after.name, after.workspace),
            (before.id, before.name, before.workspace)
        );
        assert_eq!((after.cwd, after.branch), (before.cwd, before.branch));
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn restart_resumes_the_conversation() -> TestResult {
        let dir = tempfile::tempdir()?;
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let saved = saved_claude(dir.path(), "echo \"args:$*\"")?;
        let id = engine.restore(&saved, WorkspaceId(1))?;
        wait_for_exit(&mut rx);

        engine.restart(id, false)?;

        wait_for_output(&mut rx, "args:--resume abc");
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn restart_fresh_skips_resume() -> TestResult {
        let dir = tempfile::tempdir()?;
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let saved = saved_claude(dir.path(), "echo \"args:$*.\"")?;
        let id = engine.restore(&saved, WorkspaceId(1))?;
        wait_for_exit(&mut rx);

        engine.restart(id, true)?;

        wait_for_output(&mut rx, "args:.");
        assert_eq!(engine.saved().1[0].agent_session, None);
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn restart_refuses_a_running_pane() -> TestResult {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5"))?;

        let running = engine.restart(id, false);
        let missing = engine.restart(PaneId(99), false);

        assert!(matches!(running, Err(CoreError::NotExited(_))));
        assert!(matches!(missing, Err(CoreError::NoSuchPane(_))));
        assert_eq!(engine.panes().len(), 1);
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn failed_restart_keeps_the_exited_pane() -> TestResult {
        let dir = tempfile::tempdir()?;
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let saved = saved_claude(dir.path(), "exit 0")?;
        let id = engine.restore(&saved, WorkspaceId(1))?;
        wait_for_exit(&mut rx);
        std::fs::remove_file(&saved.command[0])?;

        let result = engine.restart(id, false);

        assert!(matches!(result, Err(CoreError::Pty(_))));
        let info = engine.panes().remove(0);
        assert_eq!(info.id, id);
        assert!(info.state.is_exited());
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn restart_keeps_the_pane_size() -> TestResult {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(sh("exit 3"))?;
        wait_for_exit(&mut rx);
        let size = Size { rows: 10, cols: 30 };
        engine.resize(Size::DEFAULT, &[PaneSize { pane: id, size }]);

        engine.restart(id, false)?;

        assert_eq!(engine.snapshot(id).ok_or("no snapshot")?.size, size);
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn restart_continues_seq() -> TestResult {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(sh("echo hello"))?;
        wait_for_exit(&mut rx);
        let before = engine.snapshot(id).ok_or("no snapshot")?.seq;

        engine.restart(id, false)?;

        let events = wait_for(&mut rx, |ev| matches!(ev, EngineEvent::Output { .. }));
        assert!(matches!(
            events.last(),
            Some(EngineEvent::Output { seq, .. }) if *seq > before
        ));
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn restore_fails_without_the_branch() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let (_, saved) = engine.saved();
        engine.discard(id)?;

        let result = engine.restore(&saved[0], WorkspaceId(1));

        assert!(matches!(result, Err(CoreError::Worktree(_))));
        assert!(engine.panes().is_empty());
        Ok(())
    }

    #[test]
    fn restore_orphans_opens_a_shell_in_each_unknown_worktree() -> TestResult {
        let repo = crate::worktree::tests::repo()?;
        let engine = Engine::new(EngineConfig::default());
        engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
        let saved = engine.saved().1.remove(0).worktree.ok_or("no worktree")?;
        engine.shutdown();
        let repos = std::slice::from_ref(&saved.repo);

        let known = std::slice::from_ref(&saved.path);
        assert!(engine.restore_orphans(repos, known).is_empty());
        let results = engine.restore_orphans(repos, &[]);

        assert!(matches!(results[..], [Ok(_)]));
        let info = engine.panes().remove(0);
        assert_eq!(info.name, "test");
        assert_eq!(info.branch.as_deref(), Some("octo/test"));
        assert!(info.restored);
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn unknown_profile_is_an_error() {
        let engine = Engine::new(EngineConfig::default());
        let err = engine.spawn(SpawnRequest::profile("nope")).unwrap_err();
        assert!(matches!(err, CoreError::UnknownProfile(_)));
    }
}
