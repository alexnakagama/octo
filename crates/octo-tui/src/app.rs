//! Client state and input handling. No I/O: events in, [`Action`]s out.

mod board_mode;
mod diff_view;
mod digest;
mod entry;
mod input;
mod menu;
mod modes;
mod mouse;
mod navigator;
mod overview;
mod palette_mode;
mod panes;
mod phone_view;
mod prefix;
mod previews;
mod pull_request;
mod reply;
mod reviewing;
mod scroll;
mod server;
mod sidebar;
mod spawning;
#[cfg(test)]
mod tests;
mod theme_pick;

pub use diff_view::{DiffSplit, DiffView};
#[cfg(test)]
pub use entry::PULSE_FRAMES;
pub(crate) use entry::is_shell;
pub use entry::{PaneEntry, PulseKind};
pub use modes::{
    Action, CatchUpView, MenuFor, Mode, NavRow, Pending, PrPreview, PromptFor, ReplyKind,
    SplitChoice,
};
pub use prefix::Prefix;
pub use sidebar::{SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH, SidebarGroup, SidebarOrder};

use modes::Reply;
use mouse::WorkspaceDrag;
use sidebar::{SidebarDrag, SidebarResize};

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use octo_client::Welcome;
use octo_protocol::{
    AgentState, AwayDigest, GithubStatus, PaneId, RepoInfo, Size, WebStatus, WorkspaceId,
    WorkspaceInfo,
};
use ratatui::layout::Rect;

use crate::icons::IconSet;
use crate::issues::IssuePicker;
use crate::review::Comment;
use crate::search::Search;
use crate::select::Selection;
use crate::spawn::SpawnForm;
use crate::split::{Dir, Splits};
use crate::theme::{NamedTheme, Theme};
use crate::toast::{Toast, ToastKind, Toasts};

/// How long transient status messages stay visible.
pub(crate) const FLASH_FOR: Duration = Duration::from_secs(4);

/// What is remembered of a workspace that is not on screen.
#[derive(Default)]
struct View {
    focused: Option<PaneId>,
    zoomed: bool,
    splits: Option<Splits>,
}

/// How many agents are in each state, as the status line shows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StateCounts {
    /// Those that need the user, whatever their state.
    pub waiting: usize,
    pub working: usize,
    pub idle: usize,
    pub exited: usize,
}

/// What the daemon said about the folder the welcome screen describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub cwd: String,
    /// `None` until the daemon answers.
    pub repo: Option<RepoInfo>,
    /// Comes later than `repo`: it asks GitHub.
    pub github: Option<GithubStatus>,
}

pub struct App {
    /// The machine the daemon runs on; `None` when it is this one.
    pub host: Option<String>,
    /// Why the daemon can't be reached; set from [`App::go_offline`] until
    /// [`App::resync`].
    pub offline: Option<String>,
    /// The prefix was the last key pressed while offline. Kept apart from
    /// `mode`, which has to survive the outage.
    offline_prefix: bool,
    /// Only while the workspace is empty.
    pub launch: Option<Launch>,
    /// What happened while no client was attached, kept for the session.
    pub away: Option<AwayDigest>,
    /// Every pane of the session, in every workspace.
    pub panes: Vec<PaneEntry>,
    pub workspaces: Vec<WorkspaceInfo>,
    /// The workspace on screen.
    pub current: WorkspaceId,
    /// Focus, zoom and splits remembered for the workspaces that are not on screen.
    views: HashMap<WorkspaceId, View>,
    /// Always a leaf of `splits`; no tree means no focus. Change it only
    /// through [`App::show`].
    focused: Option<PaneId>,
    /// The panes on screen, laid out as split tiles.
    pub splits: Option<Splits>,
    pub mode: Mode,
    /// Only in [`Mode::Scroll`].
    pub search: Option<Search>,
    /// The text being typed in [`Mode::Prompt`], [`Mode::Palette`] or a
    /// [`Reply`].
    pub input: String,
    /// Open on top of [`Mode::Overview`]; it then takes every key.
    pub reply: Option<Reply>,
    /// A workspace we asked for, to switch to once we know it.
    pending_workspace: Option<WorkspaceId>,
    awaiting_workspace: bool,
    /// Set while [`Mode::Diff`] is open, or a merge is confirmed from it.
    pub diff: Option<DiffView>,
    /// The new agent form; `Some` exactly while in [`Mode::Spawn`].
    pub spawn: Option<SpawnForm>,
    /// The issue picker; `Some` while in [`Mode::Issues`].
    pub issues: Option<IssuePicker>,
    /// The worktree choice last sent, where the next form starts.
    spawn_worktree: bool,
    /// The forms of the starts not answered yet, oldest first.
    sent_spawns: VecDeque<SpawnForm>,
    /// Review comments not sent yet, kept until the pane goes.
    pub drafts: HashMap<PaneId, Vec<Comment>>,
    /// Files marked as viewed: their path, and the fingerprint their changes
    /// had. Kept like `drafts`.
    pub viewed: HashMap<PaneId, HashMap<String, u64>>,
    /// Pastes whose Enter is still to go: the pane, when it was pasted and
    /// what it was. At most one per pane.
    pending_enter: Vec<(PaneId, Instant, &'static str)>,
    pub profiles: Vec<String>,
    pub prefix: Prefix,
    pub wide_sidebar: bool,
    /// The full sidebar's width; a small terminal may draw it narrower.
    pub sidebar_width: u16,
    pub sidebar_order: SidebarOrder,
    /// Show only the focused pane.
    pub zoomed: bool,
    /// Show the changed files beside the diff.
    pub diff_files: bool,
    /// Color the code in diffs by syntax.
    pub diff_highlight: bool,
    pub diff_split: DiffSplit,
    pub frame: usize,
    /// Cards side by side in the overview, 0 for its list; the run loop sets
    /// it from the screen size.
    pub overview_cols: usize,
    /// Columns and rows of text the preview shows, as last drawn.
    pub preview_size: (u16, u16),
    /// How far the help screen scrolls and the rows of one of its pages; the
    /// event loop keeps it up to date with the screen.
    pub help_bounds: (usize, usize),
    /// The daemon's version, as it announced it.
    pub server_version: String,
    /// A release newer than this client, as the daemon announced it.
    pub latest_version: Option<String>,
    /// The phone view's status, once the daemon has sent it.
    pub web: Option<WebStatus>,
    /// Whether the next pairing code lets the phone reply.
    pub pair_reply: bool,
    pub pr_preview: Option<PrPreview>,
    pub catch_up: Option<CatchUpView>,
    pub toasts: Toasts,
    /// The size each pane was last asked to be.
    sent_sizes: HashMap<PaneId, Size>,
    /// The full-area size last sent as the default for new panes.
    sent_default: Option<Size>,
    /// Focus this pane as soon as it appears (we asked for it).
    pending_focus: Option<PaneId>,
    /// A split asked for by the picker, waiting for its new agent: the pane to
    /// split and the direction. Cleared when the spawn fails.
    pending_split: Option<(PaneId, Dir)>,
    /// Actions raised by server messages, drained by [`App::take_actions`].
    queued: Vec<Action>,
    /// When each pane last raised a notification.
    notified: HashMap<PaneId, Instant>,
    cwd: Option<String>,
    /// The user's home directory, `~` in the new agent form.
    pub home: Option<String>,
    /// A divider being dragged: its split index and the split's area.
    drag: Option<(usize, Rect)>,
    /// An agent being dragged in the sidebar to a new place.
    pub sidebar_drag: Option<SidebarDrag>,
    /// A workspace being dragged in the bar to a new place.
    pub workspace_drag: Option<WorkspaceDrag>,
    /// The sidebar's edge being dragged.
    pub sidebar_resize: Option<SidebarResize>,
    /// The left button is down since it opened a link.
    link_pressed: bool,
    /// When the sidebar's edge was last pressed, unless it was dragged since.
    sidebar_press: Option<Instant>,
    /// Text being selected with the mouse.
    pub selection: Option<Selection>,
    /// Mouse capture is on for the whole session.
    pub mouse: bool,
    /// The terminal has a Nerd Font, so the status line can use its arrows.
    pub nerd_font: bool,
    /// Whether a state change makes the agent glow for a moment.
    pub animations: bool,
    pub icons: IconSet,
    /// The colors in use, not counting a preview; draw with [`App::theme`].
    pub saved_theme: Theme,
    /// The name `saved_theme` is picked by: a custom theme may look like a
    /// preset.
    pub saved_theme_name: String,
    /// The user's own themes, listed after the presets.
    pub custom_themes: Vec<NamedTheme>,
}

impl App {
    pub fn new(welcome: Welcome, cwd: Option<String>, prefix: Prefix, mouse: bool) -> Self {
        let panes: Vec<PaneEntry> = welcome
            .panes
            .into_iter()
            .map(|info| PaneEntry::new(info, Size::DEFAULT))
            .collect();
        let mut workspaces = welcome.workspaces;
        workspaces.sort_by_key(|w| (w.order, w.id));
        let current = workspaces.first().map_or(WorkspaceId(1), |w| w.id);
        let first = panes
            .iter()
            .find(|p| p.info.workspace == current)
            .map(|p| p.info.id);
        let empty = panes.is_empty() && !welcome.profiles.is_empty();
        let mut app = App {
            host: None,
            offline: None,
            offline_prefix: false,
            launch: None,
            away: welcome.away,
            focused: first,
            splits: first.map(Splits::new),
            panes,
            input: String::new(),
            reply: None,
            pending_workspace: None,
            awaiting_workspace: false,
            workspaces,
            current,
            views: HashMap::new(),
            mode: Mode::Normal,
            diff: None,
            spawn: None,
            spawn_worktree: false,
            issues: None,
            sent_spawns: VecDeque::new(),
            drafts: HashMap::new(),
            viewed: HashMap::new(),
            pending_enter: Vec::new(),
            profiles: welcome.profiles,
            prefix,
            wide_sidebar: true,
            sidebar_width: SIDEBAR_WIDTH,
            sidebar_order: SidebarOrder::Created,
            zoomed: false,
            diff_files: true,
            diff_highlight: true,
            diff_split: DiffSplit::Auto,
            frame: 0,
            overview_cols: 1,
            preview_size: (80, 20),
            help_bounds: (usize::MAX, 1),
            server_version: welcome.server_version,
            latest_version: None,
            web: None,
            pair_reply: false,
            pr_preview: None,
            catch_up: None,
            toasts: Toasts::default(),
            sent_sizes: HashMap::new(),
            sent_default: None,
            pending_focus: None,
            pending_split: None,
            queued: Vec::new(),
            notified: HashMap::new(),
            cwd,
            home: std::env::var("HOME").ok().filter(|h| !h.is_empty()),
            drag: None,
            sidebar_drag: None,
            workspace_drag: None,
            sidebar_resize: None,
            link_pressed: false,
            sidebar_press: None,
            selection: None,
            search: None,
            mouse,
            nerd_font: false,
            animations: true,
            icons: IconSet::default(),
            saved_theme: Theme::default(),
            saved_theme_name: "default".to_owned(),
            custom_themes: Vec::new(),
        };
        if empty {
            app.open_spawn(0, None);
        }
        app
    }

    /// Every theme by name: the presets, then the custom ones. The theme
    /// picker's rows index this.
    pub fn themes(&self) -> impl Iterator<Item = (&str, Theme)> {
        let custom = self.custom_themes.iter();
        Theme::presets()
            .map(|(name, theme)| -> (&str, Theme) { (name, theme) })
            .chain(custom.map(|t| (t.name.as_str(), t.theme)))
    }

    /// The colors to draw with: the highlighted theme while the theme picker
    /// is open, otherwise [`App::saved_theme`].
    pub fn theme(&self) -> Theme {
        let preview = match self.mode {
            Mode::ThemePick { selected } => self.themes().nth(selected),
            _ => None,
        };
        preview.map_or(self.saved_theme, |(_, theme)| theme)
    }

    /// The pane that gets the keys.
    pub fn focused(&self) -> Option<PaneId> {
        self.focused
    }

    /// The cursor shape the focused pane's program asked for.
    pub fn cursor_style(&self) -> vt100::CursorStyle {
        self.focused_entry()
            .map(|p| p.mirror.screen().cursor_style())
            .unwrap_or_default()
    }

    pub fn focused_entry(&self) -> Option<&PaneEntry> {
        let id = self.focused?;
        self.panes.iter().find(|p| p.info.id == id)
    }

    /// The panes of the current workspace: the pinned ones first, then the
    /// others, each in the order set by hand.
    pub fn current_panes(&self) -> impl Iterator<Item = &PaneEntry> {
        let mut panes: Vec<&PaneEntry> = self
            .panes
            .iter()
            .filter(|p| p.info.workspace == self.current)
            .collect();
        panes.sort_by_key(|p| (!p.info.pinned, p.info.order, p.info.id));
        panes.into_iter()
    }

    /// Whether the current workspace has no panes.
    pub fn workspace_empty(&self) -> bool {
        self.current_panes().next().is_none()
    }

    #[cfg(test)]
    pub fn flash(&self) -> Option<&str> {
        let info = self.toasts.iter().find(|t| t.kind == ToastKind::Info);
        info.map(|t| t.text.as_str())
    }

    /// Whether the workspace bar is shown: only with 2 or more workspaces.
    pub fn show_bar(&self) -> bool {
        self.workspaces.len() >= 2
    }

    /// Panes of workspace `ws` that need the user.
    pub fn waiting_in(&self, ws: WorkspaceId) -> usize {
        self.panes
            .iter()
            .filter(|p| p.info.workspace == ws && p.info.needs_attention())
            .count()
    }

    pub fn waiting_count(&self) -> usize {
        self.panes
            .iter()
            .filter(|p| p.info.needs_attention())
            .count()
    }

    /// Agents of every workspace by state. Each one is counted once, and
    /// needing attention wins over the state.
    pub fn state_counts(&self) -> StateCounts {
        let mut counts = StateCounts::default();
        for p in &self.panes {
            let n = if p.info.needs_attention() {
                &mut counts.waiting
            } else {
                match p.info.state {
                    AgentState::Waiting => &mut counts.waiting,
                    AgentState::Working | AgentState::Starting => &mut counts.working,
                    AgentState::Idle => &mut counts.idle,
                    AgentState::Exited { .. } => &mut counts.exited,
                }
            };
            *n += 1;
        }
        counts
    }

    pub fn set_flash(&mut self, msg: impl Into<String>) {
        self.toast(msg.into(), ToastKind::Info, None);
    }

    fn toast(&mut self, text: String, kind: ToastKind, pane: Option<PaneId>) {
        self.toasts.push(Toast {
            text,
            kind,
            pane,
            born: Instant::now(),
        });
    }

    fn entry_mut(&mut self, id: PaneId) -> Option<&mut PaneEntry> {
        self.panes.iter_mut().find(|p| p.info.id == id)
    }

    /// Advances animations and expires toasts.
    pub fn tick(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        let now = octo_protocol::now_ms();
        for pane in &mut self.panes {
            pane.settle(now);
        }
        if let Some(sel) = self.selection.as_mut() {
            sel.autoscroll();
        }
        self.toasts.expire(Instant::now(), FLASH_FOR);
        self.submit_review();
        self.request_launch();
    }

    /// Returns the actions raised since the last call by anything other than
    /// input.
    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.queued)
    }
}
