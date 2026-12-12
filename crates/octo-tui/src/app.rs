//! Client state and input handling. No I/O: events in, [`Action`]s out.

use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, Instant};

use octo_client::Welcome;
use octo_protocol::{
    AgentState, ClientMsg, PaneId, PaneInfo, PaneSize, ServerMsg, Size, SpawnRequest, WorkspaceId,
    WorkspaceInfo,
};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::keys;
use crate::mirror::PaneMirror;
use crate::view::Target;

/// How long transient status messages stay visible.
const FLASH_FOR: Duration = Duration::from_secs(4);
/// Minimum gap between notifications for one pane; state heuristics can flap.
const NOTIFY_COOLDOWN: Duration = Duration::from_secs(10);
/// Lines scrolled per wheel notch.
const WHEEL_LINES: isize = 3;

/// The key that starts an octo command. The default is Ctrl-B, as in tmux.
/// Agent CLIs may bind it too (Claude Code uses it to background a task), so
/// it can be changed with `prefix` in the config file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefix {
    code: KeyCode,
    modifiers: KeyModifiers,
}

impl Default for Prefix {
    fn default() -> Self {
        Prefix {
            code: KeyCode::Char('b'),
            modifiers: KeyModifiers::CONTROL,
        }
    }
}

impl Prefix {
    /// Parses `C-Space` or `C-<char>`.
    pub fn parse(s: &str) -> Result<Prefix, String> {
        let invalid = || format!("invalid prefix `{s}`: expected `C-Space` or `C-<char>`");
        let name = s.strip_prefix("C-").ok_or_else(invalid)?;
        let c = if name == "Space" {
            ' '
        } else {
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => c.to_ascii_lowercase(),
                _ => return Err(invalid()),
            }
        };
        let prefix = Prefix {
            code: KeyCode::Char(c),
            ..Prefix::default()
        };
        match keys::encode(prefix.key(), false).as_deref() {
            None => Err(format!("invalid prefix `{s}`: terminals can't send it")),
            Some(b"\x1b" | b"\r" | b"\t") => Err(format!(
                "invalid prefix `{s}`: terminals can't tell it from Esc, Enter or Tab"
            )),
            Some(_) => Ok(prefix),
        }
    }

    /// The key press that sends this prefix to a program.
    fn key(&self) -> KeyEvent {
        KeyEvent::new(self.code, self.modifiers)
    }

    /// Whether `key` is the prefix. Characters are compared by the byte they
    /// send, because terminals report some under another name (Ctrl-Space as
    /// Ctrl-@, Ctrl-\ as Ctrl-4).
    pub fn matches(&self, key: &KeyEvent) -> bool {
        matches!(key.code, KeyCode::Char(_))
            && key.modifiers.contains(self.modifiers)
            && keys::encode(KeyEvent::new(key.code, self.modifiers), false)
                == keys::encode(self.key(), false)
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            KeyCode::Char(' ') => f.write_str("Ctrl-Space"),
            KeyCode::Char(c) => write!(f, "Ctrl-{}", c.to_ascii_uppercase()),
            code => write!(f, "Ctrl-{code}"),
        }
    }
}

/// How panes are arranged on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutOpts {
    /// Show only the focused pane.
    pub zoomed: bool,
    /// Most panes shown at once.
    pub max_tiles: usize,
}

impl Default for LayoutOpts {
    fn default() -> Self {
        LayoutOpts {
            zoomed: false,
            max_tiles: 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Send(ClientMsg),
    SetMouseCapture(bool),
    /// Tell the user, outside the UI, that something needs them.
    Notify {
        title: String,
        body: String,
    },
    Detach,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// The prefix key was pressed; the next key is an octo command.
    Prefix,
    /// Choosing an agent profile to start.
    Spawn {
        selected: usize,
        /// Give the agent its own git worktree.
        worktree: bool,
    },
    /// Looking through the focused pane's history; keys aren't forwarded.
    Scroll,
    /// Reading what the focused pane's agent changed, held in [`App::diff`].
    Diff,
    /// Browsing every pane in [`App::overview_order`].
    Overview {
        selected: usize,
    },
    /// Waiting for a `y` before doing something that can't be undone.
    Confirm(Pending),
    /// Typing a line of text into [`App::input`].
    Prompt(PromptFor),
    /// The menu opened by clicking the current workspace in the bar; `selected`
    /// indexes [`WORKSPACE_MENU`].
    WorkspaceMenu {
        workspace: WorkspaceId,
        selected: usize,
    },
}

/// The entries of [`Mode::WorkspaceMenu`], in order.
pub const WORKSPACE_MENU: [&str; 2] = ["Rename", "Close"];

/// What the text typed in [`Mode::Prompt`] is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptFor {
    /// The new name of a workspace.
    Rename(WorkspaceId),
    /// The new name of an agent pane.
    RenamePane(PaneId),
}

/// An action awaiting confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pending {
    Merge(PaneId),
    Discard(PaneId),
    CloseWorkspace(WorkspaceId),
    /// Stop the daemon and every agent in it.
    Quit,
}

impl Pending {
    pub fn pane(self) -> Option<PaneId> {
        match self {
            Pending::Merge(pane) | Pending::Discard(pane) => Some(pane),
            Pending::CloseWorkspace(_) | Pending::Quit => None,
        }
    }
}

/// The changes in a pane's worktree, as last fetched from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffView {
    pub pane: PaneId,
    pub lines: Vec<String>,
    /// Index of the first visible line.
    pub offset: usize,
    /// The server cut the diff short.
    pub truncated: bool,
}

/// How the sidebar (and `n`/`p`) order the panes of a workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarOrder {
    /// Creation order.
    #[default]
    Created,
    /// Agents that need you first, then working, starting, idle and exited.
    Attention,
}

pub struct PaneEntry {
    pub info: PaneInfo,
    pub mirror: PaneMirror,
}

pub struct App {
    /// Every pane of the session, in every workspace.
    pub panes: Vec<PaneEntry>,
    pub workspaces: Vec<WorkspaceInfo>,
    /// The workspace on screen.
    pub current: WorkspaceId,
    /// Focus and zoom remembered for the workspaces that are not on screen.
    views: HashMap<WorkspaceId, (Option<PaneId>, bool)>,
    pub focused: Option<PaneId>,
    pub mode: Mode,
    /// The text being typed in [`Mode::Prompt`].
    pub input: String,
    /// A workspace we asked for, to switch to once we know it.
    pending_workspace: Option<WorkspaceId>,
    awaiting_workspace: bool,
    /// Set while [`Mode::Diff`] is open, or a merge is confirmed from it.
    pub diff: Option<DiffView>,
    pub profiles: Vec<String>,
    pub prefix: Prefix,
    pub show_sidebar: bool,
    pub sidebar_order: SidebarOrder,
    /// Show only the focused pane.
    pub zoomed: bool,
    /// Most panes shown at once when tiled.
    pub max_tiles: usize,
    pub frame: usize,
    flash: Option<(String, Instant)>,
    /// The size each pane was last asked to be.
    sent_sizes: HashMap<PaneId, Size>,
    /// The full-area size last sent as the default for new panes.
    sent_default: Option<Size>,
    /// Focus this pane as soon as it appears (we asked for it).
    pending_focus: Option<PaneId>,
    /// Actions raised by server messages, drained by [`App::take_actions`].
    queued: Vec<Action>,
    /// When each pane last raised a notification.
    notified: HashMap<PaneId, Instant>,
    cwd: Option<String>,
    /// Mouse capture is on for the whole session.
    pub mouse: bool,
}

impl App {
    pub fn new(
        welcome: Welcome,
        cwd: Option<String>,
        prefix: Prefix,
        layout: LayoutOpts,
        mouse: bool,
    ) -> Self {
        let panes: Vec<PaneEntry> = welcome
            .panes
            .into_iter()
            .map(|info| PaneEntry {
                info,
                mirror: PaneMirror::new(Size::DEFAULT),
            })
            .collect();
        let mode = if panes.is_empty() && !welcome.profiles.is_empty() {
            Mode::Spawn {
                selected: 0,
                worktree: false,
            }
        } else {
            Mode::Normal
        };
        let mut workspaces = welcome.workspaces;
        workspaces.sort_by_key(|w| w.id);
        let current = workspaces.first().map_or(WorkspaceId(1), |w| w.id);
        App {
            focused: panes
                .iter()
                .find(|p| p.info.workspace == current)
                .map(|p| p.info.id),
            panes,
            input: String::new(),
            pending_workspace: None,
            awaiting_workspace: false,
            workspaces,
            current,
            views: HashMap::new(),
            mode,
            diff: None,
            profiles: welcome.profiles,
            prefix,
            show_sidebar: true,
            sidebar_order: SidebarOrder::default(),
            zoomed: layout.zoomed,
            max_tiles: layout.max_tiles.max(1),
            frame: 0,
            flash: None,
            sent_sizes: HashMap::new(),
            sent_default: None,
            pending_focus: None,
            queued: Vec::new(),
            notified: HashMap::new(),
            cwd,
            mouse,
        }
    }

    pub fn focused_entry(&self) -> Option<&PaneEntry> {
        let id = self.focused?;
        self.panes.iter().find(|p| p.info.id == id)
    }

    /// The panes of the current workspace, in id order.
    pub fn current_panes(&self) -> impl Iterator<Item = &PaneEntry> {
        self.panes
            .iter()
            .filter(|p| p.info.workspace == self.current)
    }

    /// The panes of the current workspace in the order the sidebar shows them.
    pub fn sidebar_order(&self) -> Vec<PaneId> {
        let mut ids: Vec<PaneId> = self.current_panes().map(|p| p.info.id).collect();
        if self.sidebar_order == SidebarOrder::Attention {
            let waiting = self.waiting_by_age();
            let rank = |id: PaneId| -> (u8, usize, PaneId) {
                if let Some(at) = waiting.iter().position(|&w| w == id) {
                    return (0, at, id);
                }
                let state = self
                    .panes
                    .iter()
                    .find(|p| p.info.id == id)
                    .map(|p| p.info.state);
                let class = match state {
                    Some(AgentState::Waiting) => 0,
                    Some(AgentState::Working) => 1,
                    Some(AgentState::Starting) => 2,
                    Some(AgentState::Idle) => 3,
                    Some(AgentState::Exited { .. }) | None => 4,
                };
                (class, 0, id)
            };
            ids.sort_by_key(|&id| rank(id));
        }
        ids
    }

    /// The focused pane's position among [`App::current_panes`].
    pub fn focused_index(&self) -> Option<usize> {
        let id = self.focused?;
        self.current_panes().position(|p| p.info.id == id)
    }

    fn workspace_of(&self, pane: PaneId) -> Option<WorkspaceId> {
        self.panes
            .iter()
            .find(|p| p.info.id == pane)
            .map(|p| p.info.workspace)
    }

    /// Shows workspace `id`, restoring the focus and zoom it had when left.
    pub fn switch_workspace(&mut self, id: WorkspaceId) {
        if id == self.current || !self.workspaces.iter().any(|w| w.id == id) {
            return;
        }
        if self.mode == Mode::Scroll {
            let leave = self.leave_scroll();
            self.queued.extend(leave);
        }
        if self.reviewed_pane().is_some() {
            self.leave_review();
        }
        self.views.insert(self.current, (self.focused, self.zoomed));
        self.load_view(id);
    }

    /// Makes `id` the current workspace with its remembered focus and zoom.
    fn load_view(&mut self, id: WorkspaceId) {
        self.current = id;
        let (focus, zoomed) = self.views.get(&id).copied().unwrap_or((None, false));
        self.focused = focus
            .filter(|f| self.workspace_of(*f) == Some(id))
            .or_else(|| self.current_panes().next().map(|p| p.info.id));
        self.zoomed = zoomed;
    }

    /// Focuses `id`, switching to its workspace first when it is elsewhere.
    fn focus_pane(&mut self, id: PaneId) {
        if let Some(ws) = self.workspace_of(id) {
            self.switch_workspace(ws);
        }
        self.focused = Some(id);
    }

    pub fn flash(&self) -> Option<&str> {
        self.flash.as_ref().map(|(s, _)| s.as_str())
    }

    /// Whether the workspace bar is shown: only with 2 or more workspaces.
    pub fn show_bar(&self) -> bool {
        self.workspaces.len() >= 2
    }

    /// Panes of workspace `ws` that need the user.
    pub fn waiting_in(&self, ws: WorkspaceId) -> usize {
        self.panes
            .iter()
            .filter(|p| p.info.workspace == ws && p.info.state.needs_attention())
            .count()
    }

    pub fn waiting_count(&self) -> usize {
        self.panes
            .iter()
            .filter(|p| p.info.state.needs_attention())
            .count()
    }

    fn set_flash(&mut self, msg: impl Into<String>) {
        self.flash = Some((msg.into(), Instant::now()));
    }

    fn entry_mut(&mut self, id: PaneId) -> Option<&mut PaneEntry> {
        self.panes.iter_mut().find(|p| p.info.id == id)
    }

    /// Advances animations and expires the flash message.
    pub fn tick(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        if self
            .flash
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() > FLASH_FOR)
        {
            self.flash = None;
        }
    }

    /// The panes to draw when `fits` tiles fit on screen: only the focused one
    /// when zoomed, else a window of consecutive panes containing it.
    pub fn visible(&self, fits: usize) -> Vec<PaneId> {
        let Some(focus) = self.focused_index() else {
            return Vec::new();
        };
        if self.zoomed {
            return self
                .current_panes()
                .nth(focus)
                .map_or(Vec::new(), |p| vec![p.info.id]);
        }
        let n = self.max_tiles.min(fits).max(1);
        let ids: Vec<PaneId> = self.current_panes().map(|p| p.info.id).collect();
        let start = (focus / n * n).min(ids.len().saturating_sub(n));
        ids.into_iter().skip(start).take(n).collect()
    }

    /// Records the sizes wanted for new panes (`default`) and for the visible
    /// ones; returns a resize request carrying only what changed.
    pub fn set_sizes(&mut self, default: Size, sizes: Vec<PaneSize>) -> Option<Action> {
        let changed: Vec<PaneSize> = sizes
            .into_iter()
            .filter(|s| self.sent_sizes.get(&s.pane) != Some(&s.size))
            .collect();
        if changed.is_empty() && self.sent_default == Some(default) {
            return None;
        }
        self.sent_default = Some(default);
        for s in &changed {
            self.sent_sizes.insert(s.pane, s.size);
        }
        Some(Action::Send(ClientMsg::Resize {
            default,
            panes: changed,
        }))
    }

    /// The size the focused pane was last asked to be.
    fn focused_size(&self) -> Size {
        self.focused
            .and_then(|id| self.sent_sizes.get(&id).copied())
            .or(self.sent_default)
            .unwrap_or(Size::DEFAULT)
    }

    /// Returns the actions raised since the last call by anything other than
    /// input.
    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.queued)
    }

    /// Applies a pane update, notifying if an unfocused pane started waiting.
    fn update(&mut self, info: PaneInfo) {
        let id = info.id;
        let Some(e) = self.entry_mut(id) else {
            return;
        };
        let started_waiting = !e.info.state.needs_attention() && info.state.needs_attention();
        e.info = info;
        if !started_waiting || self.focused == Some(id) {
            return;
        }
        if self
            .notified
            .get(&id)
            .is_some_and(|at| at.elapsed() < NOTIFY_COOLDOWN)
        {
            return;
        }
        let Some(body) = self
            .entry_mut(id)
            .map(|e| format!("{} is waiting", e.info.name))
        else {
            return;
        };
        self.notified.insert(id, Instant::now());
        self.set_flash(body.clone());
        self.queued.push(Action::Notify {
            title: "octo".into(),
            body,
        });
    }

    pub fn on_server(&mut self, msg: ServerMsg) {
        match msg {
            ServerMsg::Snapshot {
                pane,
                seq,
                size,
                data,
            } => {
                if let Some(e) = self.entry_mut(pane) {
                    e.mirror.reset(size, seq, &data);
                }
            }
            ServerMsg::Output { pane, seq, data } => {
                if let Some(e) = self.entry_mut(pane) {
                    e.mirror.apply(seq, &data);
                }
            }
            ServerMsg::PaneAdded(info) => self.upsert(info),
            ServerMsg::PaneUpdated(info) => self.update(info),
            ServerMsg::PaneRemoved { pane } => self.remove(pane),
            ServerMsg::Panes(list) => {
                let keep: Vec<PaneId> = list.iter().map(|i| i.id).collect();
                let gone: Vec<PaneId> = self
                    .panes
                    .iter()
                    .map(|p| p.info.id)
                    .filter(|id| !keep.contains(id))
                    .collect();
                for id in gone {
                    self.remove(id);
                }
                for info in list {
                    self.upsert(info);
                }
            }
            ServerMsg::Spawned { pane } => {
                if self.panes.iter().any(|p| p.info.id == pane) {
                    self.focus_new(pane);
                } else {
                    self.pending_focus = Some(pane);
                }
            }
            ServerMsg::Error { message } | ServerMsg::Notice { message } => self.set_flash(message),
            ServerMsg::Diff {
                pane,
                text,
                truncated,
            } => self.open_diff(pane, &text, truncated),
            ServerMsg::WorkspaceAdded(info) | ServerMsg::WorkspaceUpdated(info) => {
                let id = info.id;
                match self.workspaces.iter_mut().find(|w| w.id == id) {
                    Some(w) => *w = info,
                    None => {
                        self.workspaces.push(info);
                        self.workspaces.sort_by_key(|w| w.id);
                    }
                }
                if self.pending_workspace == Some(id) {
                    self.pending_workspace = None;
                    self.open_new_workspace(id);
                }
            }
            ServerMsg::WorkspaceRemoved { workspace } => {
                self.workspaces.retain(|w| w.id != workspace);
                self.views.remove(&workspace);
                // The menu hangs off the bar entry: close it when either goes.
                if let Mode::WorkspaceMenu { workspace: ws, .. } = self.mode
                    && (ws == workspace || !self.show_bar())
                {
                    self.mode = Mode::Normal;
                }
                if self.current == workspace
                    && let Some(first) = self.workspaces.first().map(|w| w.id)
                {
                    if self.mode == Mode::Scroll {
                        let leave = self.leave_scroll();
                        self.queued.extend(leave);
                    }
                    self.load_view(first);
                }
            }
            ServerMsg::Welcome { .. }
            | ServerMsg::Ok
            | ServerMsg::Waited(_)
            | ServerMsg::Captured { .. } => {}
            ServerMsg::WorkspaceCreated { workspace } => {
                if !std::mem::take(&mut self.awaiting_workspace) {
                    return;
                }
                if self.workspaces.iter().any(|w| w.id == workspace) {
                    self.open_new_workspace(workspace);
                } else {
                    self.pending_workspace = Some(workspace);
                }
            }
        }
    }

    /// Shows a diff we asked for, unless the user has since moved on.
    fn open_diff(&mut self, pane: PaneId, text: &str, truncated: bool) {
        if self.mode != Mode::Normal || self.focused != Some(pane) {
            return;
        }
        self.diff = Some(DiffView {
            pane,
            lines: text.lines().map(str::to_owned).collect(),
            offset: 0,
            truncated,
        });
        self.mode = Mode::Diff;
    }

    /// The pane the diff view or the confirmation prompt is about.
    fn reviewed_pane(&self) -> Option<PaneId> {
        match self.mode {
            Mode::Diff => self.diff.as_ref().map(|d| d.pane),
            Mode::Confirm(pending) => pending.pane(),
            _ => None,
        }
    }

    fn leave_review(&mut self) {
        self.mode = Mode::Normal;
        self.diff = None;
    }

    fn upsert(&mut self, info: PaneInfo) {
        let id = info.id;
        if let Some(e) = self.entry_mut(id) {
            e.info = info;
        } else {
            let size = self.sent_default.unwrap_or(Size::DEFAULT);
            let pos = self.panes.partition_point(|p| p.info.id < id);
            self.panes.insert(
                pos,
                PaneEntry {
                    info,
                    mirror: PaneMirror::new(size),
                },
            );
        }
        let here = self.workspace_of(id) == Some(self.current);
        if (self.focused.is_none() && here) || self.pending_focus == Some(id) {
            self.focus_new(id);
            self.pending_focus = None;
        }
    }

    /// Moves focus because the server said so, which ends scroll mode and any
    /// review of another pane.
    fn focus_new(&mut self, id: PaneId) {
        if let Some(ws) = self.workspace_of(id) {
            self.switch_workspace(ws);
        }
        if self.reviewed_pane().is_some_and(|pane| pane != id) {
            self.leave_review();
        }
        if self.mode == Mode::Scroll && self.focused != Some(id) {
            let leave = self.leave_scroll();
            self.queued.extend(leave);
        }
        self.focused = Some(id);
    }

    fn remove(&mut self, id: PaneId) {
        let Some(pos) = self.panes.iter().position(|p| p.info.id == id) else {
            return;
        };
        if self.mode == Mode::Scroll && self.focused == Some(id) {
            let leave = self.leave_scroll();
            self.queued.extend(leave);
        }
        if self.reviewed_pane() == Some(id) {
            self.leave_review();
        }
        let here = self.focused_index().filter(|_| self.focused == Some(id));
        self.panes.remove(pos);
        self.notified.remove(&id);
        self.sent_sizes.remove(&id);
        if let Some(at) = here {
            let ids: Vec<PaneId> = self.current_panes().map(|p| p.info.id).collect();
            self.focused = ids.get(at.min(ids.len().saturating_sub(1))).copied();
        }
        if let Mode::Overview { selected } = self.mode {
            let last = self.panes.len().saturating_sub(1);
            self.mode = Mode::Overview {
                selected: selected.min(last),
            };
        }
    }

    /// Overview rows: waiting panes by age, then the rest by id.
    pub fn overview_order(&self) -> Vec<PaneId> {
        let mut order = self.waiting_by_age();
        let mut rest: Vec<PaneId> = self
            .panes
            .iter()
            .map(|p| p.info.id)
            .filter(|id| !order.contains(id))
            .collect();
        rest.sort();
        order.extend(rest);
        order
    }

    fn on_key_overview(&mut self, key: KeyEvent, selected: usize) -> Vec<Action> {
        let order = self.overview_order();
        let last = order.len().saturating_sub(1);
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                self.mode = Mode::Overview {
                    selected: (selected + 1).min(last),
                };
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.mode = Mode::Overview {
                    selected: selected.saturating_sub(1).min(last),
                };
            }
            KeyCode::Enter => {
                if let Some(&id) = order.get(selected) {
                    self.focus_pane(id);
                }
                self.mode = Mode::Normal;
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('o') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    fn focus_offset(&mut self, delta: isize) {
        let ids = self.sidebar_order();
        if ids.is_empty() {
            return;
        }
        let cur = self
            .focused
            .and_then(|f| ids.iter().position(|&id| id == f))
            .unwrap_or(0);
        let next = (cur as isize + delta).rem_euclid(ids.len() as isize) as usize;
        self.focused = Some(ids[next]);
    }

    /// Panes that need attention: permission prompts first, then longest-waiting
    /// first (ties by id).
    fn waiting_by_age(&self) -> Vec<PaneId> {
        let mut v: Vec<_> = self
            .panes
            .iter()
            .filter(|p| p.info.state.needs_attention())
            .map(|p| {
                let permission = p
                    .info
                    .activity
                    .as_ref()
                    .is_some_and(|a| a.kind == octo_protocol::ActivityKind::Permission);
                (!permission, p.info.state_since, p.info.id)
            })
            .collect();
        v.sort();
        v.into_iter().map(|(_, _, id)| id).collect()
    }

    /// Focuses the longest-waiting pane; from a waiting pane, the next one in that order.
    fn focus_next_waiting(&mut self) {
        let list = self.waiting_by_age();
        if list.is_empty() {
            self.set_flash("no agent is waiting");
            return;
        }
        let next = self
            .focused
            .and_then(|f| list.iter().position(|&id| id == f))
            .map_or(0, |i| (i + 1) % list.len());
        self.focus_pane(list[next]);
    }

    pub fn on_paste(&mut self, text: String) -> Vec<Action> {
        if self.mode != Mode::Normal {
            return Vec::new();
        }
        let Some(entry) = self.focused_entry() else {
            return Vec::new();
        };
        let data = if entry.mirror.screen().bracketed_paste() {
            format!("\x1b[200~{text}\x1b[201~").into_bytes()
        } else {
            text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
        };
        vec![Action::Send(ClientMsg::Input {
            pane: entry.info.id,
            data,
        })]
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Action> {
        match self.mode {
            Mode::Normal => self.on_key_normal(key),
            Mode::Prefix => {
                self.mode = Mode::Normal;
                self.on_key_prefix(key)
            }
            Mode::Spawn { selected, worktree } => self.on_key_spawn(key, selected, worktree),
            Mode::Scroll => self.on_key_scroll(key),
            Mode::Diff => self.on_key_diff(key),
            Mode::Confirm(pending) => self.on_key_confirm(key, pending),
            Mode::Overview { selected } => self.on_key_overview(key, selected),
            Mode::Prompt(what) => self.on_key_prompt(key, what),
            Mode::WorkspaceMenu {
                workspace,
                selected,
            } => self.on_key_workspace_menu(key, workspace, selected),
        }
    }

    fn on_key_workspace_menu(
        &mut self,
        key: KeyEvent,
        workspace: WorkspaceId,
        selected: usize,
    ) -> Vec<Action> {
        let last = WORKSPACE_MENU.len() - 1;
        let pick = match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.mode = Mode::WorkspaceMenu {
                    workspace,
                    selected: selected.saturating_sub(1),
                };
                return Vec::new();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.mode = Mode::WorkspaceMenu {
                    workspace,
                    selected: (selected + 1).min(last),
                };
                return Vec::new();
            }
            KeyCode::Enter => selected,
            KeyCode::Char('r') => 0,
            KeyCode::Char('c') => 1,
            KeyCode::Esc | KeyCode::Char('q') => {
                self.mode = Mode::Normal;
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        self.workspace_menu_pick(workspace, pick);
        Vec::new()
    }

    /// Opens the menu for `workspace`, leaving scroll mode or the diff view first.
    fn open_workspace_menu(&mut self, workspace: WorkspaceId) -> Vec<Action> {
        let actions = if self.mode == Mode::Scroll {
            self.leave_scroll()
        } else {
            Vec::new()
        };
        if self.reviewed_pane().is_some() {
            self.leave_review();
        }
        self.mode = Mode::WorkspaceMenu {
            workspace,
            selected: 0,
        };
        actions
    }

    /// Runs entry `i` of [`WORKSPACE_MENU`] for `workspace`.
    fn workspace_menu_pick(&mut self, workspace: WorkspaceId, i: usize) {
        self.mode = Mode::Normal;
        match i {
            0 => {
                // Start from the current name, so a small fix is a small edit.
                self.input = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == workspace)
                    .map(|w| w.name.clone())
                    .unwrap_or_default();
                self.mode = Mode::Prompt(PromptFor::Rename(workspace));
            }
            1 => {
                if self.workspaces.len() < 2 {
                    self.set_flash("can't close the last workspace");
                } else {
                    self.mode = Mode::Confirm(Pending::CloseWorkspace(workspace));
                }
            }
            _ => {}
        }
    }

    /// Edits [`App::input`]; Enter applies it, Esc drops it.
    fn on_key_prompt(&mut self, key: KeyEvent, what: PromptFor) -> Vec<Action> {
        match key.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                let text = std::mem::take(&mut self.input);
                let text = text.trim();
                match what {
                    PromptFor::Rename(workspace) if !text.is_empty() => {
                        return vec![Action::Send(ClientMsg::RenameWorkspace {
                            workspace,
                            name: text.to_owned(),
                        })];
                    }
                    PromptFor::RenamePane(pane) => {
                        let unchanged = self
                            .panes
                            .iter()
                            .find(|p| p.info.id == pane)
                            .is_none_or(|p| p.info.name == text);
                        if !text.is_empty() && !unchanged {
                            return vec![Action::Send(ClientMsg::RenamePane {
                                pane,
                                name: text.to_owned(),
                            })];
                        }
                    }
                    PromptFor::Rename(_) => {}
                }
            }
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.input.push(c);
            }
            _ => {}
        }
        Vec::new()
    }

    /// Shows a workspace we just created and asks what to call it.
    fn open_new_workspace(&mut self, id: WorkspaceId) {
        self.switch_workspace(id);
        self.input.clear();
        self.mode = Mode::Prompt(PromptFor::Rename(id));
    }

    /// Switches `delta` workspaces along the list, wrapping.
    fn workspace_offset(&mut self, delta: isize) {
        let len = self.workspaces.len() as isize;
        let Some(at) = self.workspaces.iter().position(|w| w.id == self.current) else {
            return;
        };
        let next = (at as isize + delta).rem_euclid(len.max(1)) as usize;
        if let Some(id) = self.workspaces.get(next).map(|w| w.id) {
            self.switch_workspace(id);
        }
    }

    /// Handles a mouse event already resolved to a [`Target`] by `view::hit`.
    /// Left presses focus tiles, toggle zoom and pick overview rows.
    pub fn on_mouse(&mut self, ev: MouseEvent, target: Option<Target>) -> Vec<Action> {
        if let Some(actions) = self.on_wheel_or_passthrough(&ev, target) {
            return actions;
        }
        if ev.kind != MouseEventKind::Down(MouseButton::Left) {
            return Vec::new();
        }
        if matches!(self.mode, Mode::Overview { .. }) {
            match target {
                Some(Target::OverviewRow(i)) => {
                    if let Some(&id) = self.overview_order().get(i) {
                        self.focus_pane(id);
                    }
                    self.mode = Mode::Normal;
                }
                Some(Target::OverviewOutside) => self.mode = Mode::Normal,
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::WorkspaceMenu { workspace, .. } = self.mode {
            match target {
                Some(Target::MenuItem(i)) => self.workspace_menu_pick(workspace, i),
                Some(Target::MenuOutside) => self.mode = Mode::Normal,
                _ => {}
            }
            return Vec::new();
        }
        if !matches!(self.mode, Mode::Normal | Mode::Scroll | Mode::Diff) {
            return Vec::new();
        }
        match target {
            Some(Target::Workspace(id)) if id == self.current => self.open_workspace_menu(id),
            Some(Target::Workspace(id)) => {
                // Leaving scroll mode is queued by `switch_workspace`.
                self.switch_workspace(id);
                self.take_actions()
            }
            Some(Target::Header(id)) if self.focused == Some(id) => {
                self.zoomed = !self.zoomed;
                Vec::new()
            }
            Some(Target::Sidebar(id) | Target::Header(id) | Target::Term { pane: id, .. })
                if self.focused != Some(id) =>
            {
                let actions = if self.mode == Mode::Scroll {
                    self.leave_scroll()
                } else {
                    Vec::new()
                };
                self.focus_new(id);
                actions
            }
            _ => Vec::new(),
        }
    }

    /// Wheel events and events for a program that asked for the mouse.
    /// `None` means the event is neither and the caller should go on.
    fn on_wheel_or_passthrough(
        &mut self,
        ev: &MouseEvent,
        target: Option<Target>,
    ) -> Option<Vec<Action>> {
        let dir: isize = match ev.kind {
            MouseEventKind::ScrollUp => 1,
            MouseEventKind::ScrollDown => -1,
            _ => 0,
        };
        // Overview: the wheel moves the selection.
        if let Mode::Overview { selected } = self.mode {
            if dir != 0 {
                let last = self.overview_order().len().saturating_sub(1);
                self.mode = Mode::Overview {
                    selected: selected.saturating_add_signed(-dir).min(last),
                };
            }
            return (dir != 0).then(Vec::new);
        }
        // Diff view: the wheel scrolls the diff.
        if self.mode == Mode::Diff {
            if dir != 0 {
                let page = usize::from(self.focused_size().rows.max(1));
                if let Some(diff) = self.diff.as_mut() {
                    let last = diff.lines.len().saturating_sub(page);
                    let step = WHEEL_LINES.unsigned_abs();
                    diff.offset = if dir > 0 {
                        diff.offset.saturating_sub(step)
                    } else {
                        diff.offset + step
                    }
                    .min(last);
                }
                return Some(Vec::new());
            }
            return None;
        }
        if !matches!(self.mode, Mode::Normal | Mode::Scroll) {
            return None;
        }
        // Passthrough to a program that asked for mouse events.
        if self.mode == Mode::Normal
            && let Some(Target::Term { pane, col, row }) = target
            && self.focused == Some(pane)
            && let Some(entry) = self.focused_entry()
        {
            let screen = entry.mirror.screen();
            let mode = screen.mouse_protocol_mode();
            if mode != vt100::MouseProtocolMode::None {
                let data = keys::encode_mouse(ev, col, row, mode, screen.mouse_protocol_encoding());
                return Some(data.map_or_else(Vec::new, |data| {
                    vec![Action::Send(ClientMsg::Input { pane, data })]
                }));
            }
        }
        if dir == 0 {
            return None;
        }
        let pane = match target {
            Some(Target::Sidebar(id) | Target::Header(id) | Target::Term { pane: id, .. }) => id,
            _ => return Some(Vec::new()),
        };
        let mut actions = Vec::new();
        if self.focused != Some(pane) {
            if self.mode == Mode::Scroll {
                actions = self.leave_scroll();
            }
            self.focus_new(pane);
        }
        if dir > 0 {
            if self.mode != Mode::Scroll {
                self.mode = Mode::Scroll;
                if !self.mouse {
                    actions.push(Action::SetMouseCapture(true));
                }
            }
            if let Some(mirror) = self.focused_mirror_mut() {
                mirror.scroll_by(WHEEL_LINES);
            }
        } else if self.mode == Mode::Scroll {
            if let Some(mirror) = self.focused_mirror_mut() {
                mirror.scroll_by(-WHEEL_LINES);
            }
            if self
                .focused_mirror_mut()
                .is_some_and(|m| m.scroll_offset() == 0)
            {
                actions.extend(self.leave_scroll());
            }
        }
        Some(actions)
    }

    /// Scrolls the focused pane by `lines` (positive is older). Does nothing
    /// outside scroll mode.
    pub fn on_scroll(&mut self, lines: isize) -> Vec<Action> {
        if self.mode == Mode::Scroll
            && let Some(mirror) = self.focused_mirror_mut()
        {
            mirror.scroll_by(lines);
        }
        Vec::new()
    }

    fn focused_mirror_mut(&mut self) -> Option<&mut PaneMirror> {
        let id = self.focused?;
        self.entry_mut(id).map(|e| &mut e.mirror)
    }

    /// Returns to the live screen and releases the mouse.
    fn leave_scroll(&mut self) -> Vec<Action> {
        self.mode = Mode::Normal;
        if let Some(mirror) = self.focused_mirror_mut() {
            mirror.scroll_to(0);
        }
        if self.mouse {
            Vec::new()
        } else {
            vec![Action::SetMouseCapture(false)]
        }
    }

    fn on_key_scroll(&mut self, key: KeyEvent) -> Vec<Action> {
        let page = self
            .focused_entry()
            .map_or(1, |e| e.mirror.screen().size().0.get() as isize);
        match key.code {
            KeyCode::PageUp => return self.on_scroll(page),
            KeyCode::PageDown => return self.on_scroll(-page),
            KeyCode::Up | KeyCode::Char('k') => return self.on_scroll(1),
            KeyCode::Down | KeyCode::Char('j') => return self.on_scroll(-1),
            KeyCode::Char('g') => {
                if let Some(mirror) = self.focused_mirror_mut() {
                    mirror.scroll_to(mirror.scrollback_len());
                }
            }
            KeyCode::Char('G') => {
                if let Some(mirror) = self.focused_mirror_mut() {
                    mirror.scroll_to(0);
                }
            }
            KeyCode::Esc | KeyCode::Char('q') => return self.leave_scroll(),
            _ => {}
        }
        Vec::new()
    }

    fn on_key_diff(&mut self, key: KeyEvent) -> Vec<Action> {
        let page = self.focused_size().rows.max(1);
        let page = usize::from(page);
        let Some(diff) = self.diff.as_mut() else {
            self.leave_review();
            return Vec::new();
        };
        let last = diff.lines.len().saturating_sub(page);
        let offset = diff.offset;
        diff.offset = match key.code {
            KeyCode::Up | KeyCode::Char('k') => offset.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => offset + 1,
            KeyCode::PageUp => offset.saturating_sub(page),
            KeyCode::PageDown => offset + page,
            KeyCode::Char('g') => 0,
            KeyCode::Char('G') => last,
            _ => offset,
        }
        .min(last);
        match key.code {
            KeyCode::Char('m') => self.mode = Mode::Confirm(Pending::Merge(diff.pane)),
            KeyCode::Esc | KeyCode::Char('q') => self.leave_review(),
            _ => {}
        }
        Vec::new()
    }

    fn on_key_confirm(&mut self, key: KeyEvent, pending: Pending) -> Vec<Action> {
        self.leave_review();
        if key.code != KeyCode::Char('y') {
            return Vec::new();
        }
        let msg = match pending {
            Pending::Merge(pane) => ClientMsg::Merge { pane },
            Pending::Discard(pane) => ClientMsg::Discard { pane },
            Pending::CloseWorkspace(workspace) => ClientMsg::CloseWorkspace { workspace },
            Pending::Quit => ClientMsg::Shutdown,
        };
        vec![Action::Send(msg)]
    }

    /// The focused pane, if it has a worktree to review; says so otherwise.
    fn focused_worktree(&mut self) -> Option<PaneId> {
        let entry = self.focused_entry()?;
        let pane = entry.info.branch.is_some().then_some(entry.info.id);
        if pane.is_none() {
            self.set_flash("this agent has no worktree");
        }
        pane
    }

    fn on_key_normal(&mut self, key: KeyEvent) -> Vec<Action> {
        if self.prefix.matches(&key) {
            self.mode = Mode::Prefix;
            return Vec::new();
        }
        let Some(entry) = self.focused_entry() else {
            return Vec::new();
        };
        if entry.info.state.is_exited() {
            self.set_flash(format!(
                "this agent has exited: {} x closes it",
                self.prefix
            ));
            return Vec::new();
        }
        let app_cursor = entry.mirror.screen().application_cursor();
        let pane = entry.info.id;
        keys::encode(key, app_cursor)
            .map(|data| vec![Action::Send(ClientMsg::Input { pane, data })])
            .unwrap_or_default()
    }

    fn on_key_prefix(&mut self, key: KeyEvent) -> Vec<Action> {
        if self.prefix.matches(&key) {
            // Prefix twice sends the prefix key itself.
            return self
                .focused
                .zip(keys::encode(self.prefix.key(), false))
                .map(|(pane, data)| vec![Action::Send(ClientMsg::Input { pane, data })])
                .unwrap_or_default();
        }
        match key.code {
            KeyCode::Char('c') => {
                if self.profiles.is_empty() {
                    self.set_flash("the server offers no agent profiles");
                } else {
                    self.mode = Mode::Spawn {
                        selected: 0,
                        worktree: false,
                    };
                }
            }
            KeyCode::Char('n') | KeyCode::Char('j') | KeyCode::Right | KeyCode::Down => {
                self.focus_offset(1);
            }
            KeyCode::Char('p') | KeyCode::Char('k') | KeyCode::Left | KeyCode::Up => {
                self.focus_offset(-1);
            }
            KeyCode::Char('C') => {
                self.awaiting_workspace = true;
                return vec![Action::Send(ClientMsg::CreateWorkspace {
                    name: None,
                    cwd: None,
                })];
            }
            KeyCode::Char('S') => {
                self.sidebar_order = match self.sidebar_order {
                    SidebarOrder::Created => SidebarOrder::Attention,
                    SidebarOrder::Attention => SidebarOrder::Created,
                };
            }
            KeyCode::Char('r') => {
                if let Some(entry) = self.focused_entry() {
                    let (id, name) = (entry.info.id, entry.info.name.clone());
                    self.input = name;
                    self.mode = Mode::Prompt(PromptFor::RenamePane(id));
                }
            }
            KeyCode::Char(',') => {
                self.input.clear();
                self.mode = Mode::Prompt(PromptFor::Rename(self.current));
            }
            KeyCode::Char('&') => {
                if self.workspaces.len() < 2 {
                    self.set_flash("can't close the last workspace");
                } else {
                    self.mode = Mode::Confirm(Pending::CloseWorkspace(self.current));
                }
            }
            KeyCode::Char('(') => self.workspace_offset(-1),
            KeyCode::Char(')') => self.workspace_offset(1),
            KeyCode::Char(d @ '1'..='9') => {
                let idx = usize::from(d as u8 - b'1');
                if let Some(id) = self.workspaces.get(idx).map(|w| w.id) {
                    self.switch_workspace(id);
                }
            }
            KeyCode::Char('a') => self.focus_next_waiting(),
            KeyCode::Char('o') => {
                let selected = self
                    .focused
                    .and_then(|f| self.overview_order().iter().position(|&id| id == f))
                    .unwrap_or(0);
                self.mode = Mode::Overview { selected };
            }
            KeyCode::Char('s') => self.show_sidebar = !self.show_sidebar,
            KeyCode::Char('z') => self.zoomed = !self.zoomed,
            KeyCode::Char('[') => {
                if self.focused.is_some() {
                    self.mode = Mode::Scroll;
                    return if self.mouse {
                        Vec::new()
                    } else {
                        vec![Action::SetMouseCapture(true)]
                    };
                }
            }
            KeyCode::Char('x') => {
                if let Some(pane) = self.focused {
                    return vec![Action::Send(ClientMsg::Close { pane })];
                }
            }
            KeyCode::Char('v') => {
                if let Some(pane) = self.focused_worktree() {
                    return vec![Action::Send(ClientMsg::Diff { pane })];
                }
            }
            KeyCode::Char('m') => {
                if let Some(pane) = self.focused_worktree() {
                    self.mode = Mode::Confirm(Pending::Merge(pane));
                }
            }
            KeyCode::Char('X') => {
                if let Some(pane) = self.focused_worktree() {
                    self.mode = Mode::Confirm(Pending::Discard(pane));
                }
            }
            KeyCode::Char('q') => self.mode = Mode::Confirm(Pending::Quit),
            KeyCode::Char('d') => return vec![Action::Detach],
            _ => {}
        }
        Vec::new()
    }

    fn on_key_spawn(&mut self, key: KeyEvent, selected: usize, worktree: bool) -> Vec<Action> {
        let len = self.profiles.len();
        let choose = |app: &mut App, i: usize| {
            app.mode = Mode::Normal;
            let Some(profile) = app.profiles.get(i) else {
                return Vec::new();
            };
            let ws_cwd = app
                .workspaces
                .iter()
                .find(|w| w.id == app.current)
                .and_then(|w| w.cwd.as_ref());
            let req = SpawnRequest {
                cwd: if ws_cwd.is_some() {
                    None
                } else {
                    app.cwd.clone()
                },
                workspace: Some(app.current),
                worktree,
                ..SpawnRequest::profile(profile.clone())
            };
            vec![Action::Send(ClientMsg::Spawn(req))]
        };
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.mode = Mode::Spawn {
                    selected: (selected + len - 1) % len.max(1),
                    worktree,
                };
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.mode = Mode::Spawn {
                    selected: (selected + 1) % len.max(1),
                    worktree,
                };
            }
            KeyCode::Char('w') => {
                self.mode = Mode::Spawn {
                    selected,
                    worktree: !worktree,
                };
            }
            KeyCode::Enter => return choose(self, selected),
            KeyCode::Char(d @ '1'..='9') => return choose(self, usize::from(d as u8 - b'1')),
            KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use octo_protocol::AgentState;

    use super::*;

    fn info(id: u32, state: AgentState) -> PaneInfo {
        PaneInfo {
            id: PaneId(id),
            workspace: WorkspaceId(1),
            name: format!("p{id}"),
            command: vec!["sh".into()],
            cwd: None,
            state,
            title: None,
            branch: None,
            changes: None,
            restored: false,
            state_since: 0,
            activity: None,
        }
    }

    fn ws(id: u32, name: &str) -> WorkspaceInfo {
        WorkspaceInfo {
            id: WorkspaceId(id),
            name: name.into(),
            cwd: None,
        }
    }

    fn in_ws(id: u32, workspace: u32, state: AgentState) -> PaneInfo {
        PaneInfo {
            workspace: WorkspaceId(workspace),
            ..info(id, state)
        }
    }

    /// Panes 1, 2 in workspace 1 and 3, 4 in workspace 2.
    fn two_workspaces() -> App {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Idle),
            in_ws(3, 2, AgentState::Idle),
            in_ws(4, 2, AgentState::Idle),
        ]);
        a.on_server(ServerMsg::WorkspaceAdded(ws(2, "two")));
        a
    }

    fn app(panes: Vec<PaneInfo>) -> App {
        App::new(
            Welcome {
                server_version: "test".into(),
                panes,
                workspaces: vec![ws(1, "main")],
                profiles: vec!["claude".into(), "shell".into()],
            },
            Some("/repo".into()),
            Prefix::default(),
            LayoutOpts::default(),
            false,
        )
    }

    #[test]
    fn switch_keeps_focus_per_workspace() {
        let mut a = two_workspaces();
        a.focused = Some(PaneId(2));
        a.zoomed = true;
        a.switch_workspace(WorkspaceId(2));
        assert_eq!(a.focused, Some(PaneId(3)));
        assert!(!a.zoomed);
        a.focused = Some(PaneId(4));
        a.switch_workspace(WorkspaceId(1));
        assert_eq!(a.focused, Some(PaneId(2)));
        assert!(a.zoomed);
        a.switch_workspace(WorkspaceId(2));
        assert_eq!(a.focused, Some(PaneId(4)));
        a.on_server(ServerMsg::WorkspaceRemoved {
            workspace: WorkspaceId(2),
        });
        assert_eq!(a.current, WorkspaceId(1));
        assert_eq!(a.focused, Some(PaneId(2)));
    }

    #[test]
    fn waiting_jumps_across_workspaces() {
        let mut a = two_workspaces();
        a.on_server(ServerMsg::PaneUpdated(in_ws(4, 2, AgentState::Waiting)));
        a.focus_next_waiting();
        assert_eq!(a.current, WorkspaceId(2));
        assert_eq!(a.focused, Some(PaneId(4)));
        a.switch_workspace(WorkspaceId(1));
        a.mode = Mode::Overview { selected: 0 };
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.current, WorkspaceId(2));
        assert_eq!(a.focused, Some(PaneId(4)));
    }

    #[test]
    fn visible_only_current() {
        let mut a = two_workspaces();
        assert_eq!(a.visible(4), vec![PaneId(1), PaneId(2)]);
        a.focus_offset(1);
        a.focus_offset(1);
        assert_eq!(a.focused, Some(PaneId(1)));
        a.switch_workspace(WorkspaceId(2));
        assert_eq!(a.visible(4), vec![PaneId(3), PaneId(4)]);
        // A pane that appears elsewhere doesn't steal focus.
        a.on_server(ServerMsg::PaneAdded(info(5, AgentState::Idle)));
        assert_eq!(a.focused, Some(PaneId(3)));
    }

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn prefix() -> KeyEvent {
        KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL)
    }

    #[test]
    fn empty_session_opens_spawn_menu_and_spawns_in_cwd() {
        let mut a = app(vec![]);
        assert_eq!(
            a.mode,
            Mode::Spawn {
                selected: 0,
                worktree: false
            }
        );
        a.on_key(press(KeyCode::Down));
        let actions = a.on_key(press(KeyCode::Enter));
        let [Action::Send(ClientMsg::Spawn(req))] = actions.as_slice() else {
            panic!("expected spawn, got {actions:?}")
        };
        assert_eq!(req.profile, "shell");
        assert_eq!(req.cwd.as_deref(), Some("/repo"));
        assert!(!req.worktree);
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn spawn_menu_toggles_worktree() {
        let mut a = app(vec![]);
        a.on_key(press(KeyCode::Char('w')));
        a.on_key(press(KeyCode::Down));
        let actions = a.on_key(press(KeyCode::Enter));
        let [Action::Send(ClientMsg::Spawn(req))] = actions.as_slice() else {
            panic!("expected spawn, got {actions:?}")
        };
        assert!(req.worktree);
    }

    #[test]
    fn notice_is_flashed() {
        let mut a = app(vec![]);
        a.on_server(ServerMsg::Notice {
            message: "kept branch octo/x".into(),
        });
        assert_eq!(a.flash(), Some("kept branch octo/x"));
    }

    #[test]
    fn typing_goes_to_focused_pane() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        assert_eq!(a.focused, Some(PaneId(1)));
        let actions = a.on_key(press(KeyCode::Char('x')));
        assert_eq!(
            actions,
            vec![Action::Send(ClientMsg::Input {
                pane: PaneId(1),
                data: b"x".to_vec()
            })]
        );
    }

    #[test]
    fn prefix_commands() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.on_key(prefix());
        assert_eq!(a.mode, Mode::Prefix);
        a.on_key(press(KeyCode::Char('n')));
        assert_eq!(a.focused, Some(PaneId(2)));
        assert_eq!(a.mode, Mode::Normal);

        a.on_key(prefix());
        assert_eq!(
            a.on_key(press(KeyCode::Char('x'))),
            vec![Action::Send(ClientMsg::Close { pane: PaneId(2) })]
        );
        a.on_key(prefix());
        assert_eq!(a.on_key(press(KeyCode::Char('d'))), vec![Action::Detach]);
    }

    #[test]
    fn workspace_prefix_commands() {
        let mut a = two_workspaces();
        let key = |a: &mut App, c: char| {
            a.on_key(prefix());
            a.on_key(press(KeyCode::Char(c)))
        };
        key(&mut a, '2');
        assert_eq!(a.current, WorkspaceId(2));
        key(&mut a, ')');
        assert_eq!(a.current, WorkspaceId(1));
        key(&mut a, '(');
        assert_eq!(a.current, WorkspaceId(2));
        key(&mut a, '9');
        assert_eq!(a.current, WorkspaceId(2));

        // Close asks first.
        assert!(key(&mut a, '&').is_empty());
        assert_eq!(
            a.mode,
            Mode::Confirm(Pending::CloseWorkspace(WorkspaceId(2)))
        );
        assert_eq!(
            a.on_key(press(KeyCode::Char('y'))),
            vec![Action::Send(ClientMsg::CloseWorkspace {
                workspace: WorkspaceId(2)
            })]
        );

        // Rename: Enter sends, an empty name keeps the old one.
        key(&mut a, ',');
        for c in " dev ".chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
        assert_eq!(
            a.on_key(press(KeyCode::Enter)),
            vec![Action::Send(ClientMsg::RenameWorkspace {
                workspace: WorkspaceId(2),
                name: "dev".into()
            })]
        );
        key(&mut a, ',');
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        key(&mut a, ',');
        a.on_key(press(KeyCode::Char('x')));
        assert!(a.on_key(press(KeyCode::Esc)).is_empty());
        assert_eq!(a.mode, Mode::Normal);

        // New: ask the server, then prompt for a name once it exists.
        assert_eq!(
            key(&mut a, 'C'),
            vec![Action::Send(ClientMsg::CreateWorkspace {
                name: None,
                cwd: None
            })]
        );
        a.on_server(ServerMsg::WorkspaceCreated {
            workspace: WorkspaceId(3),
        });
        assert_eq!(a.mode, Mode::Normal);
        a.on_server(ServerMsg::WorkspaceAdded(ws(3, "3")));
        assert_eq!(a.current, WorkspaceId(3));
        assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(3))));
    }

    fn ids(a: &App) -> Vec<u32> {
        a.sidebar_order().iter().map(|p| p.0).collect()
    }

    #[test]
    fn created_order_is_insertion() {
        let a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Waiting),
            info(3, AgentState::Working),
        ]);
        assert_eq!(ids(&a), [1, 2, 3]);
    }

    #[test]
    fn attention_order_puts_waiting_first() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Exited { code: Some(0) }),
            info(3, AgentState::Working),
            info(4, AgentState::Waiting),
            info(5, AgentState::Starting),
            info(6, AgentState::Waiting),
            in_ws(7, 2, AgentState::Waiting),
        ]);
        a.panes[3].info.state_since = 20;
        a.panes[5].info.state_since = 10;
        a.sidebar_order = SidebarOrder::Attention;
        // Longest-waiting first, then working, starting, idle, exited.
        assert_eq!(ids(&a), [6, 4, 3, 5, 1, 2]);
    }

    #[test]
    fn next_follows_sidebar_order() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Waiting),
            info(3, AgentState::Working),
        ]);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('S')));
        assert_eq!(a.sidebar_order, SidebarOrder::Attention);
        a.focused = Some(PaneId(2));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('n')));
        assert_eq!(a.focused, Some(PaneId(3)));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('n')));
        assert_eq!(a.focused, Some(PaneId(1)));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('S')));
        assert_eq!(a.sidebar_order, SidebarOrder::Created);
    }

    #[test]
    fn prefix_r_renames_focused_pane() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('r')));
        assert_eq!(a.mode, Mode::Prompt(PromptFor::RenamePane(PaneId(1))));
        assert_eq!(a.input, "p1");
        for _ in 0..2 {
            a.on_key(press(KeyCode::Backspace));
        }
        for c in " api ".chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
        assert_eq!(
            a.on_key(press(KeyCode::Enter)),
            vec![Action::Send(ClientMsg::RenamePane {
                pane: PaneId(1),
                name: "api".into()
            })]
        );
        assert_eq!(a.mode, Mode::Normal);

        // No focused pane: `r` does nothing.
        let mut empty = app(Vec::new());
        empty.mode = Mode::Normal;
        empty.on_key(prefix());
        empty.on_key(press(KeyCode::Char('r')));
        assert_eq!(empty.mode, Mode::Normal);
    }

    #[test]
    fn rename_pane_empty_sends_nothing() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        // Unchanged name.
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('r')));
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        // Empty name.
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('r')));
        for _ in 0..2 {
            a.on_key(press(KeyCode::Backspace));
        }
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn cannot_close_the_last_workspace() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('&')));
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.flash().is_some());
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    #[test]
    fn prefix_q_asks_then_shuts_the_server_down() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.on_key(prefix());
        assert!(a.on_key(press(KeyCode::Char('q'))).is_empty());
        assert_eq!(a.mode, Mode::Confirm(Pending::Quit));
        assert_eq!(
            a.on_key(press(KeyCode::Char('y'))),
            vec![Action::Send(ClientMsg::Shutdown)]
        );
        assert_eq!(a.mode, Mode::Normal);

        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('q')));
        assert!(a.on_key(press(KeyCode::Char('n'))).is_empty());
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn default_prefix_is_ctrl_b() {
        let p = Prefix::default();
        assert_eq!(Prefix::parse("C-b"), Ok(p));
        assert!(p.matches(&ctrl('b')));
        assert!(!p.matches(&press(KeyCode::Char('b'))));
        assert!(!p.matches(&ctrl('a')));
        assert_eq!(p.to_string(), "Ctrl-B");
    }

    #[test]
    fn parses_ctrl_space() {
        let p = Prefix::parse("C-Space").unwrap();
        assert!(p.matches(&ctrl(' ')));
        assert!(p.matches(&ctrl('@')));
        assert!(!p.matches(&press(KeyCode::Char(' '))));
        assert!(!p.matches(&ctrl('b')));
        assert_eq!(p.to_string(), "Ctrl-Space");
    }

    #[test]
    fn parses_prefix_chars() {
        let p = Prefix::parse("C-a").unwrap();
        assert_eq!(Prefix::parse("C-A"), Ok(p));
        assert!(p.matches(&ctrl('a')));
        assert!(!p.matches(&press(KeyCode::Char('a'))));
        assert!(!p.matches(&ctrl(' ')));
        assert_eq!(p.to_string(), "Ctrl-A");
        // Legacy terminals report Ctrl-\ as Ctrl-4.
        assert!(Prefix::parse("C-\\").unwrap().matches(&ctrl('4')));
    }

    #[test]
    fn rejects_bad_prefixes() {
        for s in [
            "", "a", "C-", "C-ab", "M-a", "C-space", "C-é", "C-[", "C-m", "C-M", "C-i",
        ] {
            assert!(Prefix::parse(s).is_err(), "{s:?}");
        }
    }

    #[test]
    fn custom_prefix_replaces_ctrl_space() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.prefix = Prefix::parse("C-a").unwrap();
        let send = |data: u8| {
            vec![Action::Send(ClientMsg::Input {
                pane: PaneId(1),
                data: vec![data],
            })]
        };
        assert_eq!(a.on_key(ctrl(' ')), send(0));
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.on_key(ctrl('a')).is_empty());
        assert_eq!(a.mode, Mode::Prefix);
        assert_eq!(a.on_key(ctrl('a')), send(1), "a double prefix sends it");
        assert_eq!(a.mode, Mode::Normal);

        a.on_server(ServerMsg::PaneUpdated(info(
            1,
            AgentState::Exited { code: Some(0) },
        )));
        a.on_key(press(KeyCode::Char('x')));
        assert_eq!(a.flash(), Some("this agent has exited: Ctrl-A x closes it"));
    }

    #[test]
    fn jumps_to_waiting_agent() {
        let mut a = app(vec![
            info(1, AgentState::Working),
            info(2, AgentState::Idle),
            info(3, AgentState::Waiting),
        ]);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('a')));
        assert_eq!(a.focused, Some(PaneId(3)));
        assert_eq!(a.waiting_count(), 1);
    }

    #[test]
    fn waiting_visits_oldest_first_and_wraps() {
        let waiting = |id, since| {
            let mut i = info(id, AgentState::Waiting);
            i.state_since = since;
            i
        };
        let mut a = app(vec![
            info(1, AgentState::Working),
            waiting(2, 300),
            waiting(3, 100),
            waiting(4, 200),
        ]);
        let mut seen = Vec::new();
        for _ in 0..4 {
            a.on_key(prefix());
            a.on_key(press(KeyCode::Char('a')));
            seen.push(a.focused);
        }
        let ids = [3, 4, 2, 3].map(|n| Some(PaneId(n)));
        assert_eq!(seen, ids);
    }

    #[test]
    fn permission_prompts_come_first() {
        let waiting = |id, since, kind: Option<octo_protocol::ActivityKind>| {
            let mut i = info(id, AgentState::Waiting);
            i.state_since = since;
            i.activity = kind.map(|kind| octo_protocol::Activity {
                kind,
                text: String::new(),
            });
            i
        };
        use octo_protocol::ActivityKind::{Permission, TurnDone};
        let mut a = app(vec![
            waiting(1, 100, Some(TurnDone)),
            waiting(2, 300, Some(Permission)),
            waiting(3, 200, Some(Permission)),
            info(4, AgentState::Idle),
        ]);
        let ids = |v: [u32; 4]| v.map(PaneId).to_vec();
        assert_eq!(a.overview_order(), ids([3, 2, 1, 4]));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('a')));
        assert_eq!(a.focused, Some(PaneId(3)));
    }

    #[test]
    fn overview_moves_and_enter_focuses() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Waiting),
            info(3, AgentState::Idle),
        ]);
        assert_eq!(a.focused, Some(PaneId(1)));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('o')));
        // order: 2 (waiting), 1, 3; pane 1 is focused -> index 1
        assert_eq!(a.mode, Mode::Overview { selected: 1 });
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('j')));
        assert_eq!(a.mode, Mode::Overview { selected: 2 });
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused, Some(PaneId(3)));
    }

    #[test]
    fn overview_escape_keeps_focus_and_removal_clamps() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('o')));
        a.on_key(press(KeyCode::Down));
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
        assert_eq!(a.mode, Mode::Overview { selected: 0 });
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused, Some(PaneId(1)));
    }

    #[test]
    fn spawned_pane_gets_focus_even_if_reply_comes_first() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.on_server(ServerMsg::Spawned { pane: PaneId(2) });
        assert_eq!(a.focused, Some(PaneId(1)));
        a.on_server(ServerMsg::PaneAdded(info(2, AgentState::Starting)));
        assert_eq!(a.focused, Some(PaneId(2)));
    }

    #[test]
    fn removal_moves_focus_and_resync_replaces_panes() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.focused, Some(PaneId(2)));
        a.on_server(ServerMsg::Panes(vec![info(3, AgentState::Idle)]));
        let ids: Vec<u32> = a.panes.iter().map(|p| p.info.id.0).collect();
        assert_eq!(ids, vec![3]);
        assert_eq!(a.focused, Some(PaneId(3)));
    }

    fn waiting_notification(id: u32) -> Action {
        Action::Notify {
            title: "octo".into(),
            body: format!("p{id} is waiting"),
        }
    }

    fn update(a: &mut App, id: u32, state: AgentState) -> Vec<Action> {
        a.on_server(ServerMsg::PaneUpdated(info(id, state)));
        a.take_actions()
    }

    #[test]
    fn unfocused_pane_turning_waiting_notifies() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Working),
        ]);
        assert_eq!(
            update(&mut a, 2, AgentState::Waiting),
            vec![waiting_notification(2)]
        );
        assert_eq!(a.flash(), Some("p2 is waiting"));
    }

    #[test]
    fn focused_pane_does_not_notify() {
        let mut a = app(vec![info(1, AgentState::Working)]);
        assert!(update(&mut a, 1, AgentState::Waiting).is_empty());
        assert!(a.flash().is_none());
    }

    #[test]
    fn waiting_to_waiting_does_not_notify() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Waiting),
        ]);
        assert!(update(&mut a, 2, AgentState::Waiting).is_empty());
    }

    #[test]
    fn repeat_within_cooldown_is_suppressed() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Working),
        ]);
        assert_eq!(update(&mut a, 2, AgentState::Waiting).len(), 1);
        assert!(update(&mut a, 2, AgentState::Working).is_empty());
        assert!(update(&mut a, 2, AgentState::Waiting).is_empty());
    }

    #[test]
    fn attach_with_waiting_panes_does_not_notify() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Waiting),
        ]);
        assert!(a.take_actions().is_empty());
        a.on_server(ServerMsg::Panes(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Waiting),
            info(3, AgentState::Waiting),
        ]));
        a.on_server(ServerMsg::PaneAdded(info(4, AgentState::Waiting)));
        assert!(a.take_actions().is_empty());
    }

    #[test]
    fn exited_panes_swallow_input() {
        let mut a = app(vec![info(1, AgentState::Exited { code: Some(0) })]);
        assert!(a.on_key(press(KeyCode::Char('x'))).is_empty());
        assert!(a.flash().is_some());
    }

    #[test]
    fn resize_only_when_changed() {
        let mut a = app(vec![]);
        let s = Size { rows: 10, cols: 40 };
        let one = vec![PaneSize {
            pane: PaneId(1),
            size: s,
        }];
        assert!(a.set_sizes(s, one.clone()).is_some());
        assert!(a.set_sizes(s, one.clone()).is_none());
        let other = Size { rows: 5, cols: 20 };
        let Some(Action::Send(ClientMsg::Resize { panes, .. })) = a.set_sizes(
            s,
            vec![
                one[0],
                PaneSize {
                    pane: PaneId(2),
                    size: other,
                },
            ],
        ) else {
            panic!("expected a resize");
        };
        assert_eq!(
            panes,
            vec![PaneSize {
                pane: PaneId(2),
                size: other
            }]
        );
    }

    #[test]
    fn zoom_toggles_visible_set() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Idle),
            info(3, AgentState::Idle),
        ]);
        a.focused = Some(PaneId(2));
        assert_eq!(a.visible(4), vec![PaneId(1), PaneId(2), PaneId(3)]);
        command(&mut a, 'z');
        assert!(a.zoomed);
        assert_eq!(a.visible(4), vec![PaneId(2)]);
        command(&mut a, 'z');
        assert_eq!(a.visible(4).len(), 3);
    }

    #[test]
    fn visible_window_follows_focus() {
        let panes = (1..=6).map(|i| info(i, AgentState::Idle)).collect();
        let mut a = app(panes);
        a.max_tiles = 4;
        assert_eq!(a.visible(4), (1..=4).map(PaneId).collect::<Vec<_>>());
        a.focused = Some(PaneId(6));
        let v = a.visible(4);
        assert_eq!(v.len(), 4);
        assert!(v.contains(&PaneId(6)));
        // fewer fit than the cap
        a.focused = Some(PaneId(1));
        assert_eq!(a.visible(2), vec![PaneId(1), PaneId(2)]);
    }

    /// An app in scroll mode on pane 1, which has 3 rows and 7 of history.
    fn scrolling() -> App {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.on_server(ServerMsg::Snapshot {
            pane: PaneId(1),
            seq: 1,
            size: Size { rows: 3, cols: 10 },
            data: b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9\r\n10".to_vec(),
        });
        a.on_key(prefix());
        assert_eq!(
            a.on_key(press(KeyCode::Char('['))),
            vec![Action::SetMouseCapture(true)]
        );
        assert_eq!(a.mode, Mode::Scroll);
        a
    }

    fn offset(a: &App) -> usize {
        a.focused_entry().map_or(0, |e| e.mirror.scroll_offset())
    }

    #[test]
    fn scroll_keys_move_the_view_without_sending_input() {
        let mut a = scrolling();
        for (code, expected) in [
            (KeyCode::PageUp, 3),
            (KeyCode::Up, 4),
            (KeyCode::Char('k'), 5),
            (KeyCode::Down, 4),
            (KeyCode::Char('j'), 3),
            (KeyCode::PageDown, 0),
            (KeyCode::Char('g'), 7),
            (KeyCode::Char('G'), 0),
            (KeyCode::Char('x'), 0),
            (KeyCode::Enter, 0),
        ] {
            assert!(a.on_key(press(code)).is_empty(), "{code:?}");
            assert_eq!(offset(&a), expected, "{code:?}");
        }
        assert!(a.on_paste("text".into()).is_empty());
        assert!(a.on_key(prefix()).is_empty());
        assert_eq!(a.mode, Mode::Scroll);
    }

    #[test]
    fn leaving_scroll_mode_snaps_to_live() {
        for code in [KeyCode::Char('q'), KeyCode::Esc] {
            let mut a = scrolling();
            a.on_scroll(3);
            assert_eq!(offset(&a), 3);
            assert_eq!(a.on_key(press(code)), vec![Action::SetMouseCapture(false)]);
            assert_eq!(a.mode, Mode::Normal);
            assert_eq!(offset(&a), 0);
            a.on_scroll(3);
            assert_eq!(offset(&a), 0, "the wheel does nothing outside scroll mode");
        }
    }

    #[test]
    fn removing_the_focused_pane_leaves_scroll_mode() {
        let mut a = scrolling();
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
        assert_eq!(a.mode, Mode::Scroll);
        assert!(a.take_actions().is_empty());

        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.take_actions(), vec![Action::SetMouseCapture(false)]);
    }

    fn click() -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn two() -> App {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.focused = Some(PaneId(1));
        a
    }

    #[test]
    fn mouse_click_focuses_other_pane_and_header_toggles_zoom() {
        let mut a = two();
        a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
        assert_eq!(a.focused, Some(PaneId(2)));
        a.on_mouse(click(), Some(Target::Header(PaneId(1))));
        assert_eq!(a.focused, Some(PaneId(1)));
        assert!(!a.zoomed);
        a.on_mouse(click(), Some(Target::Header(PaneId(1))));
        assert!(a.zoomed);
    }

    #[test]
    fn mouse_click_leaves_scroll_mode_on_focus_change() {
        let mut a = scrolling();
        a.on_scroll(3);
        let id = a.panes[0].info.id;
        let other = PaneId(id.0 + 100);
        a.panes.push(PaneEntry {
            info: info(other.0, AgentState::Idle),
            mirror: PaneMirror::new(Size { rows: 3, cols: 40 }),
        });
        let actions = a.on_mouse(
            click(),
            Some(Target::Term {
                pane: other,
                col: 0,
                row: 0,
            }),
        );
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused, Some(other));
        assert_eq!(actions, vec![Action::SetMouseCapture(false)]);
    }

    #[test]
    fn mouse_overview_rows_and_outside() {
        let mut a = two();
        a.mode = Mode::Overview { selected: 0 };
        a.on_mouse(click(), Some(Target::OverviewRow(1)));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused, Some(PaneId(2)));
        a.mode = Mode::Overview { selected: 0 };
        a.on_mouse(click(), Some(Target::OverviewOutside));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused, Some(PaneId(2)));
    }

    #[test]
    fn click_current_workspace_opens_menu() {
        let mut a = two_workspaces();
        // Another workspace still switches.
        a.on_mouse(click(), Some(Target::Workspace(WorkspaceId(2))));
        assert_eq!(a.current, WorkspaceId(2));
        assert_eq!(a.mode, Mode::Normal);
        // The current one opens the menu.
        a.on_mouse(click(), Some(Target::Workspace(WorkspaceId(2))));
        assert_eq!(
            a.mode,
            Mode::WorkspaceMenu {
                workspace: WorkspaceId(2),
                selected: 0
            }
        );
        // A click outside closes it.
        a.on_mouse(click(), Some(Target::MenuOutside));
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn workspace_menu_rename_starts_from_the_name() {
        let mut a = two_workspaces();
        a.on_mouse(click(), Some(Target::Workspace(WorkspaceId(1))));
        a.on_mouse(click(), Some(Target::MenuItem(0)));
        assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(1))));
        assert_eq!(a.input, "main");
        a.on_key(press(KeyCode::Char('2')));
        assert_eq!(
            a.on_key(press(KeyCode::Enter)),
            vec![Action::Send(ClientMsg::RenameWorkspace {
                workspace: WorkspaceId(1),
                name: "main2".into()
            })]
        );
    }

    #[test]
    fn workspace_menu_close_asks_first() {
        let mut a = two_workspaces();
        a.on_mouse(click(), Some(Target::Workspace(WorkspaceId(1))));
        a.on_mouse(click(), Some(Target::MenuItem(1)));
        assert_eq!(
            a.mode,
            Mode::Confirm(Pending::CloseWorkspace(WorkspaceId(1)))
        );
        assert_eq!(
            a.on_key(press(KeyCode::Char('y'))),
            vec![Action::Send(ClientMsg::CloseWorkspace {
                workspace: WorkspaceId(1)
            })]
        );
    }

    #[test]
    fn workspace_menu_keys() {
        let mut a = two_workspaces();
        a.on_mouse(click(), Some(Target::Workspace(WorkspaceId(1))));
        a.on_key(press(KeyCode::Down));
        a.on_key(press(KeyCode::Down));
        assert_eq!(
            a.mode,
            Mode::WorkspaceMenu {
                workspace: WorkspaceId(1),
                selected: 1
            }
        );
        a.on_key(press(KeyCode::Enter));
        assert_eq!(
            a.mode,
            Mode::Confirm(Pending::CloseWorkspace(WorkspaceId(1)))
        );
        a.on_key(press(KeyCode::Esc));
        a.on_mouse(click(), Some(Target::Workspace(WorkspaceId(1))));
        a.on_key(press(KeyCode::Char('r')));
        assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(1))));
        a.on_key(press(KeyCode::Esc));
        a.on_mouse(click(), Some(Target::Workspace(WorkspaceId(1))));
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn workspace_menu_closes_when_its_workspace_goes() {
        let mut a = two_workspaces();
        a.on_mouse(click(), Some(Target::Workspace(WorkspaceId(1))));
        a.on_server(ServerMsg::WorkspaceRemoved {
            workspace: WorkspaceId(2),
        });
        // Down to one workspace: no bar, so no menu.
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn mouse_ignored_in_prefix_mode() {
        let mut a = two();
        a.mode = Mode::Prefix;
        a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
        assert_eq!(a.focused, Some(PaneId(1)));
        assert_eq!(a.mode, Mode::Prefix);
    }

    fn wheel(kind: MouseEventKind) -> MouseEvent {
        MouseEvent { kind, ..click() }
    }

    fn term(pane: u32) -> Option<Target> {
        Some(Target::Term {
            pane: PaneId(pane),
            col: 2,
            row: 1,
        })
    }

    #[test]
    fn mouse_wheel_enters_scroll_and_leaves_at_bottom() {
        let mut a = scrolling();
        a.on_key(press(KeyCode::Esc));
        a.mouse = true;
        assert_eq!(a.mode, Mode::Normal);
        let up = wheel(MouseEventKind::ScrollUp);
        assert!(a.on_mouse(up, term(1)).is_empty());
        assert_eq!(a.mode, Mode::Scroll);
        assert_eq!(a.panes[0].mirror.scroll_offset(), 3);
        let down = wheel(MouseEventKind::ScrollDown);
        assert!(a.on_mouse(down, term(1)).is_empty());
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.panes[0].mirror.scroll_offset(), 0);
    }

    #[test]
    fn mouse_wheel_without_capture_flag_asks_for_capture() {
        let mut a = scrolling();
        a.on_key(press(KeyCode::Esc));
        let up = wheel(MouseEventKind::ScrollUp);
        assert_eq!(a.on_mouse(up, term(1)), vec![Action::SetMouseCapture(true)]);
    }

    #[test]
    fn mouse_passthrough_to_program_with_mouse_mode() {
        let mut a = two();
        a.on_server(ServerMsg::Snapshot {
            pane: PaneId(1),
            seq: 1,
            size: Size { rows: 3, cols: 10 },
            data: b"\x1b[?1000h\x1b[?1006h".to_vec(),
        });
        let actions = a.on_mouse(click(), term(1));
        assert_eq!(
            actions,
            vec![Action::Send(ClientMsg::Input {
                pane: PaneId(1),
                data: b"\x1b[<0;3;2M".to_vec(),
            })]
        );
        // A click on another pane only focuses it.
        assert!(a.on_mouse(click(), term(2)).is_empty());
        assert_eq!(a.focused, Some(PaneId(2)));
    }

    #[test]
    fn mouse_wheel_moves_overview_selection_and_diff() {
        let mut a = two();
        a.mode = Mode::Overview { selected: 0 };
        a.on_mouse(wheel(MouseEventKind::ScrollDown), None);
        assert_eq!(a.mode, Mode::Overview { selected: 1 });
        a.on_mouse(wheel(MouseEventKind::ScrollUp), None);
        assert_eq!(a.mode, Mode::Overview { selected: 0 });
        a.mode = Mode::Diff;
        a.diff = Some(DiffView {
            pane: PaneId(1),
            lines: vec!["x".into(); 50],
            offset: 0,
            truncated: false,
        });
        a.on_mouse(wheel(MouseEventKind::ScrollDown), Some(Target::Diff));
        assert_eq!(a.diff.as_ref().map(|d| d.offset), Some(3));
        a.on_mouse(wheel(MouseEventKind::ScrollUp), Some(Target::Diff));
        assert_eq!(a.diff.as_ref().map(|d| d.offset), Some(0));
    }

    #[test]
    fn focusing_a_spawned_pane_leaves_scroll_mode() {
        let mut a = scrolling();
        a.on_scroll(3);
        a.on_server(ServerMsg::Spawned { pane: PaneId(2) });
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.take_actions(), vec![Action::SetMouseCapture(false)]);
        assert_eq!(a.panes[0].mirror.scroll_offset(), 0);
    }

    /// Panes 1 (with a worktree) and 2 (without), 3 rows tall.
    fn with_worktree() -> App {
        let mut first = info(1, AgentState::Idle);
        first.branch = Some("octo/p1".into());
        let mut a = app(vec![first, info(2, AgentState::Idle)]);
        a.set_sizes(
            Size { rows: 3, cols: 40 },
            vec![PaneSize {
                pane: PaneId(1),
                size: Size { rows: 3, cols: 40 },
            }],
        );
        a
    }

    fn command(a: &mut App, c: char) -> Vec<Action> {
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char(c)))
    }

    fn diff_reply(pane: u32) -> ServerMsg {
        ServerMsg::Diff {
            pane: PaneId(pane),
            text: "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n".into(),
            truncated: false,
        }
    }

    fn reviewing() -> App {
        let mut a = with_worktree();
        assert_eq!(
            command(&mut a, 'v'),
            vec![Action::Send(ClientMsg::Diff { pane: PaneId(1) })]
        );
        assert_eq!(a.mode, Mode::Normal);
        a.on_server(diff_reply(1));
        assert_eq!(a.mode, Mode::Diff);
        a
    }

    #[test]
    fn diff_view_scrolls_within_bounds_and_closes() {
        let mut a = reviewing();
        for (code, expected) in [
            (KeyCode::Up, 0),
            (KeyCode::Char('j'), 1),
            (KeyCode::Down, 2),
            (KeyCode::Char('k'), 1),
            (KeyCode::PageDown, 4),
            (KeyCode::PageUp, 1),
            (KeyCode::Char('G'), 7),
            (KeyCode::PageDown, 7),
            (KeyCode::Char('g'), 0),
            (KeyCode::Char('x'), 0),
        ] {
            assert!(a.on_key(press(code)).is_empty(), "{code:?}");
            assert_eq!(
                a.diff.as_ref().map(|d| d.offset),
                Some(expected),
                "{code:?}"
            );
        }
        assert!(a.on_paste("text".into()).is_empty());
        a.on_key(press(KeyCode::Char('q')));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.diff, None);
    }

    #[test]
    fn diff_for_an_unfocused_pane_is_ignored() {
        let mut a = with_worktree();
        a.on_server(diff_reply(2));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.diff, None);
    }

    #[test]
    fn merge_and_discard_need_a_y() {
        let pane = PaneId(1);
        for (c, msg) in [
            ('m', ClientMsg::Merge { pane }),
            ('X', ClientMsg::Discard { pane }),
        ] {
            let mut a = with_worktree();
            assert!(command(&mut a, c).is_empty());
            assert!(matches!(a.mode, Mode::Confirm(_)));
            assert!(a.on_key(press(KeyCode::Enter)).is_empty());
            assert_eq!(a.mode, Mode::Normal);

            command(&mut a, c);
            assert_eq!(a.on_key(press(KeyCode::Char('y'))), vec![Action::Send(msg)]);
            assert_eq!(a.mode, Mode::Normal);
        }
    }

    #[test]
    fn merge_can_be_confirmed_from_the_diff_view() {
        let mut a = reviewing();
        a.on_key(press(KeyCode::Char('m')));
        assert_eq!(a.mode, Mode::Confirm(Pending::Merge(PaneId(1))));
        assert_eq!(
            a.on_key(press(KeyCode::Char('y'))),
            vec![Action::Send(ClientMsg::Merge { pane: PaneId(1) })]
        );
        assert_eq!(a.diff, None);
    }

    #[test]
    fn review_commands_need_a_worktree() {
        for c in ['v', 'm', 'X'] {
            let mut a = with_worktree();
            command(&mut a, 'n');
            assert!(command(&mut a, c).is_empty(), "{c}");
            assert_eq!(a.mode, Mode::Normal);
            assert_eq!(a.flash(), Some("this agent has no worktree"));
        }
    }

    #[test]
    fn removing_the_reviewed_pane_returns_to_normal() {
        let mut confirming = with_worktree();
        command(&mut confirming, 'X');
        for mut a in [reviewing(), confirming] {
            let mode = a.mode;
            a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
            assert_eq!(a.mode, mode);
            a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
            assert_eq!(a.mode, Mode::Normal);
            assert_eq!(a.diff, None);
        }
    }

    #[test]
    fn focusing_a_spawned_pane_closes_the_diff() {
        let mut a = reviewing();
        a.on_server(ServerMsg::Spawned { pane: PaneId(2) });
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.diff, None);
    }
}
