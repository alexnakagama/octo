//! Client state and input handling. No I/O: events in, [`Action`]s out.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::time::{Duration, Instant};

use crate::away::{self, AwayRow};
use crate::board::Column;
use crate::catch_up;
use octo_client::Welcome;
use octo_protocol::{
    Activity, ActivityKind, AgentState, AwayDigest, BaseStatus, CatchUp, ClientMsg, GithubStatus,
    PaneId, PaneInfo, PaneSize, PrChecks, PrFeedback, PrState, PrTrouble, RepoInfo, ServerMsg,
    Size, SpawnRequest, WebStatus, WorkspaceId, WorkspaceInfo,
};
use octo_protocol::{paths, version};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;

use crate::commands::Command;
use crate::files::{self, FileRow};
use crate::highlight::{self, Tokens};
use crate::icons::IconSet;
use crate::issues::IssuePicker;
use crate::keys;
use crate::mirror::PaneMirror;
use crate::palette::{self, PaletteLine, PaletteRow};
use crate::review::{self, Comment, Parsed, RowKind};
use crate::search::{Hit, Query, Search};
use crate::select::Selection;
use crate::spawn::{Field, SpawnForm};
use crate::split::{Dir, Side, Splits};
use crate::theme::Theme;
use crate::toast::{Toast, ToastKind, Toasts};
use crate::view::{self, Target};

/// How old a pane's state must be before its row leaves its sidebar group.
const GROUP_HOLD_MS: u64 = 3_000;
/// How long transient status messages stay visible.
pub(crate) const FLASH_FOR: Duration = Duration::from_secs(4);
/// How long after a pasted review or a reply its Enter goes, so the program
/// doesn't take it as part of a paste. Codex needs more than 100 ms.
const ENTER_DELAY: Duration = Duration::from_millis(250);
/// Programs that run what is pasted into them, so a review gets no Enter.
const SHELLS: [&str; 5] = ["sh", "bash", "zsh", "fish", "dash"];
/// Minimum gap between notifications for one pane; state heuristics can flap.
const NOTIFY_COOLDOWN: Duration = Duration::from_secs(10);
/// Percent a split grows or shrinks per Shift+arrow.
const RESIZE_STEP: u16 = 5;
/// Lines scrolled per wheel notch.
const WHEEL_LINES: isize = 3;
/// The sidebar's width until the user sets one, and the range it can take.
pub const SIDEBAR_WIDTH: u16 = 30;
pub const SIDEBAR_MIN: u16 = 20;
pub const SIDEBAR_MAX: u16 = 80;
/// Dragging the sidebar's edge to less than this leaves the rail.
const SIDEBAR_SNAP: u16 = 14;
/// Two presses on the sidebar's edge this close together reset its width.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Send(ClientMsg),
    SetMouseCapture(bool),
    /// Tell the user, outside the UI, that something needs them.
    Notify {
        title: String,
        body: String,
    },
    /// Put this text on the system clipboard.
    Copy(String),
    /// Keep the theme of this name for future sessions.
    SaveTheme(&'static str),
    /// Keep this sidebar width for future sessions.
    SaveSidebarWidth(u16),
    Detach,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// The prefix key was pressed; the next key is an octo command.
    Prefix,
    /// Filling the new agent form, held in [`App::spawn`].
    Spawn,
    /// Choosing issues to start agents on, held in [`App::issues`].
    Issues,
    /// Choosing what fills a new split of the focused pane; the rows are
    /// [`App::split_choices`].
    SplitPick {
        dir: Dir,
        selected: usize,
    },
    /// Looking through the focused pane's history; keys aren't forwarded.
    Scroll,
    /// Reading what the focused pane's agent changed, held in [`App::diff`].
    Diff,
    /// Browsing every pane in [`App::overview_order`].
    Overview {
        selected: usize,
    },
    /// Looking at the agents by where their work stands.
    Board {
        selected: Option<PaneId>,
    },
    /// Browsing the files being changed, in [`App::file_rows`].
    Files {
        selected: usize,
    },
    /// Reading what happened while detached, in [`App::away_rows`].
    Away {
        selected: usize,
    },
    /// Choosing where to go among [`App::navigator_rows`].
    Navigator {
        selected: NavRow,
    },
    /// Choosing a workspace from a card for each.
    WorkspaceCards {
        selected: WorkspaceId,
    },
    /// Waiting for a `y` before doing something that can't be undone.
    Confirm(Pending),
    /// Typing a line of text into [`App::input`].
    Prompt(PromptFor),
    /// The menu opened by right-clicking a workspace or an agent, or clicking the
    /// current workspace; `selected` indexes [`App::menu_items`].
    Menu {
        on: MenuFor,
        selected: usize,
    },
    /// Choosing a theme; `selected` indexes [`Theme::presets`].
    ThemePick {
        selected: usize,
    },
    /// Reading what would be sent about a pull request, held in
    /// [`App::pr_preview`].
    PrPreview,
    /// Reading what the focused agent did, held in [`App::catch_up`].
    CatchUp,
    /// Looking at how to open the phone view, held in [`App::web`].
    PhoneView,
    /// Looking through the paired devices in [`App::web`]; `selected` indexes
    /// them.
    PhoneDevices {
        selected: usize,
    },
    /// Reading the help screen, `scroll` rows down.
    Help {
        scroll: usize,
    },
    /// Typing into [`App::input`] to pick among [`App::palette_lines`];
    /// `selected` is `None` when nothing matches.
    Palette {
        selected: Option<PaletteRow>,
    },
}

/// A pull request's feedback, as it would be pasted into the pane's agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrPreview {
    pub pane: PaneId,
    pub number: u64,
    pub text: String,
    /// Index of the first visible row of the wrapped text.
    pub scroll: usize,
}

/// What a pane's agent did since it was last asked something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatchUpView {
    pub pane: PaneId,
    pub data: CatchUp,
    /// Index of the first visible row of the wrapped text.
    pub scroll: usize,
}

/// One row of the navigator. The selection is kept as a row, not an index, so
/// it stays put when panes come and go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavRow {
    Workspace(WorkspaceId),
    Pane(PaneId),
}

/// One row of the split picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitChoice {
    /// An agent of this workspace that is not on screen.
    Pane(PaneId),
    /// A new agent of the profile at this index of [`App::profiles`].
    New(usize),
}

/// What a [`Mode::Menu`] acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuFor {
    /// Hangs below the workspace's bar entry.
    Workspace(WorkspaceId),
    /// Opens below the pointer, which was at (`col`, `row`) of the screen.
    Pane { pane: PaneId, col: u16, row: u16 },
}

/// What the text typed in [`Mode::Prompt`] is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptFor {
    /// The new name of a workspace.
    Rename(WorkspaceId),
    /// The new name of an agent pane.
    RenamePane(PaneId),
    /// A comment on the selected rows of [`App::diff`].
    Comment,
    /// The title of the pull request to open from a pane's worktree.
    PullRequest(PaneId),
}

/// An action awaiting confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pending {
    Merge(PaneId),
    Discard(PaneId),
    /// Close the agent and delete the worktree of a merged pull request.
    CleanUpPr(PaneId),
    /// Merge the base branch into the worktree, after a merge hit conflicts.
    Update(PaneId),
    /// Hand the worktree's conflicts to its agent.
    Resolve(PaneId),
    ClosePane(PaneId),
    CloseWorkspace(WorkspaceId),
    /// Stop the daemon and every agent in it.
    Quit,
}

impl Pending {
    pub fn pane(self) -> Option<PaneId> {
        match self {
            Pending::Merge(pane)
            | Pending::Discard(pane)
            | Pending::CleanUpPr(pane)
            | Pending::Update(pane)
            | Pending::Resolve(pane)
            | Pending::ClosePane(pane) => Some(pane),
            Pending::CloseWorkspace(_) | Pending::Quit => None,
        }
    }
}

/// An answer being given to an agent from its overview card. The text of a
/// [`ReplyKind::Text`] or [`ReplyKind::Queue`] one is in [`App::input`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub pane: PaneId,
    pub kind: ReplyKind,
    /// The pane's `state_since` and activity when this was opened.
    since: u64,
    activity: Option<Activity>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKind {
    /// A line of text, pasted and submitted.
    Text,
    /// Keys answering a permission prompt.
    Keys,
    /// A line of text the daemon holds until the agent's turn ends.
    Queue,
}

/// Why a review can't be typed into this pane now.
fn refuses_review(info: &PaneInfo) -> Option<&'static str> {
    if info.state.is_exited() {
        return Some("the agent has exited");
    }
    // Enter would answer the prompt, possibly approving it.
    let asking = info.state.needs_attention()
        && info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::Permission);
    asking.then_some("the agent is asking for permission")
}

pub(crate) fn is_shell(info: &PaneInfo) -> bool {
    info.command
        .first()
        .and_then(|c| c.rsplit('/').next())
        .is_some_and(|name| SHELLS.contains(&name))
}

/// Where closing a prompt goes: a comment returns to the diff it is on.
fn prompt_closed(what: PromptFor) -> Mode {
    match what {
        PromptFor::Comment => Mode::Diff,
        PromptFor::Rename(_) | PromptFor::RenamePane(_) | PromptFor::PullRequest(_) => Mode::Normal,
    }
}

/// Whether a diff opens with old and new code side by side.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DiffSplit {
    /// Side by side when the code area is at least [`SPLIT_FROM`] wide.
    #[default]
    Auto,
    On,
    Off,
}

/// The narrowest code area that `DiffSplit::Auto` splits.
const SPLIT_FROM: u16 = 120;

/// The changes in a pane's worktree, as last fetched from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffView {
    pub pane: PaneId,
    pub lines: Vec<String>,
    /// Index into `visible` of the first row on screen.
    pub offset: usize,
    /// The server cut the diff short.
    pub truncated: bool,
    /// The files and line numbers found in `lines`.
    pub parsed: Parsed,
    /// The row that keys act on.
    pub cursor: usize,
    /// Where a range of rows was started.
    pub anchor: Option<usize>,
    /// Whether each file is marked as viewed, which folds it to its header.
    pub viewed: Vec<bool>,
    /// The rows of `lines` on show, in order: all but header noise and the
    /// insides of folded files.
    pub visible: Vec<usize>,
    /// The syntax tokens of each row of `lines`; empty when highlighting is off.
    pub tokens: Tokens,
    /// Old and new code side by side. A pair of changed rows is then one row
    /// on show, represented by its removed row.
    pub split: bool,
}

impl DiffView {
    fn new(pane: PaneId, lines: Vec<String>, truncated: bool) -> DiffView {
        let parsed = review::parse(&lines);
        let mut diff = DiffView {
            pane,
            viewed: vec![false; parsed.files.len()],
            visible: Vec::new(),
            tokens: Tokens::new(),
            parsed,
            lines,
            offset: 0,
            truncated,
            cursor: 0,
            anchor: None,
            split: false,
        };
        diff.visible = diff.shown_rows();
        diff
    }

    /// The rows that are neither header noise nor folded away.
    fn shown_rows(&self) -> Vec<usize> {
        (0..self.lines.len())
            .filter(|&row| {
                let file = self.parsed.rows.get(row).and_then(|r| r.file);
                self.parsed.hidden.get(row) != Some(&true)
                    && self.representative(row) == row
                    && (file.is_none_or(|f| self.viewed.get(f) != Some(&true)) || self.is_fold(row))
            })
            .collect()
    }

    /// The row that stands for `row` on screen: its partner for the added row
    /// of a pair shown side by side, otherwise `row` itself.
    fn representative(&self, row: usize) -> usize {
        let added = self
            .parsed
            .rows
            .get(row)
            .is_some_and(|r| r.kind == RowKind::Added);
        match self.parsed.partner.get(&row) {
            Some(&removed) if self.split && added => removed,
            _ => row,
        }
    }

    /// Switches between one column and two. The cursor and a range stay on
    /// their code.
    fn set_split(&mut self, on: bool, page: usize) {
        let top = self.visible_row(self.offset);
        self.split = on;
        self.visible = self.shown_rows();
        self.anchor = self.anchor.map(|row| self.representative(row));
        self.offset = self.visible_index(top);
        self.move_to(self.cursor, page);
    }

    /// Whether `row` is all that shows of a viewed file.
    fn is_fold(&self, row: usize) -> bool {
        self.parsed
            .rows
            .get(row)
            .and_then(|r| r.file)
            .is_some_and(|f| {
                self.viewed.get(f) == Some(&true)
                    && self.parsed.files.get(f).is_some_and(|f| f.first_row == row)
            })
    }

    /// Where `row` is in `visible`; a row left out counts as the one before it.
    fn visible_index(&self, row: usize) -> usize {
        let row = self.representative(row);
        self.visible
            .partition_point(|&v| v <= row)
            .saturating_sub(1)
    }

    fn visible_row(&self, index: usize) -> usize {
        self.visible.get(index).copied().unwrap_or(0)
    }

    /// Folds the files marked in `viewed` and unfolds the rest. The top row
    /// stays where it is, unless the cursor needs it to move.
    fn set_viewed(&mut self, viewed: Vec<bool>, page: usize) {
        let top = self.visible_row(self.offset);
        self.viewed = viewed;
        self.visible = self.shown_rows();
        let shown = |row: usize| self.visible.binary_search(&row).is_ok();
        if self.anchor.is_some_and(|a| !shown(a) || self.is_fold(a)) {
            self.anchor = None;
        }
        self.offset = self.visible_index(top);
        self.move_to(self.cursor, page);
    }

    /// First and last row the range can reach: the hunk, or the file header,
    /// it was started in. Without a range, every row.
    fn bounds(&self) -> (usize, usize) {
        let end = self.lines.len().saturating_sub(1);
        let Some(anchor) = self.anchor else {
            return (0, end);
        };
        let starts = |&i: &usize| {
            self.parsed.rows.get(i).is_some_and(|r| {
                r.kind == RowKind::Hunk
                    || r.file
                        .and_then(|f| self.parsed.files.get(f))
                        .is_some_and(|f| f.first_row == i)
            })
        };
        let first = (0..=anchor).rev().find(starts).unwrap_or(0);
        let last = (anchor + 1..=end).find(starts).map_or(end, |i| i - 1);
        (first, last)
    }

    /// First and last row a comment made now would cover.
    pub fn selected_rows(&self) -> (usize, usize) {
        let (first, last) = self.bounds();
        let cursor = self.cursor.clamp(first, last.max(first));
        let anchor = self.anchor.unwrap_or(cursor);
        let (mut from, mut to) = (anchor.min(cursor), anchor.max(cursor));
        if self.split {
            // Only of the rows on show: a partner's partners aren't selected.
            let shown = self.visible.partition_point(|&v| v < from)
                ..self.visible.partition_point(|&v| v <= to);
            for row in self.visible.get(shown).unwrap_or_default() {
                if let Some(&partner) = self.parsed.partner.get(row) {
                    (from, to) = (from.min(partner), to.max(partner));
                }
            }
        }
        (from, to)
    }

    /// Puts the cursor on `row`, scrolling no more than needed to show it in
    /// `page` rows.
    fn move_to(&mut self, row: usize, page: usize) {
        let (first, last) = self.bounds();
        let at = self.visible_index(row.clamp(first, last.max(first)));
        self.cursor = self.visible_row(at);
        self.offset = self
            .offset
            .max((at + 1).saturating_sub(page))
            .min(at)
            .min(self.visible.len().saturating_sub(page));
    }

    /// Moves the cursor `delta` rows of those on show.
    fn move_by(&mut self, delta: isize, page: usize) {
        let at = self.visible_index(self.cursor).saturating_add_signed(delta);
        let at = at.min(self.visible.len().saturating_sub(1));
        self.move_to(self.visible_row(at), page);
    }

    /// Scrolls to `offset`, taking the cursor along if it would be left out.
    fn scroll_to(&mut self, offset: usize, page: usize) {
        self.offset = offset.min(self.visible.len().saturating_sub(page));
        let at = self
            .visible_index(self.cursor)
            .clamp(self.offset, self.offset + page - 1)
            .min(self.visible.len().saturating_sub(1));
        self.cursor = self.visible_row(at);
    }

    /// The first row of the next file, or of the previous one.
    fn file_row(&self, next: bool) -> Option<usize> {
        let mut rows = self.parsed.files.iter().map(|f| f.first_row);
        if next {
            rows.find(|&row| row > self.cursor)
        } else {
            rows.rfind(|&row| row < self.cursor)
        }
    }
}

/// Which files of `parsed` carry a mark for the changes they have now.
fn marked(marks: &HashMap<String, u64>, parsed: &Parsed) -> Vec<bool> {
    parsed
        .files
        .iter()
        .map(|f| marks.get(&f.path) == Some(&f.fingerprint))
        .collect()
}

/// Makes `hits[found]` the current match of `search`. A visible match doesn't
/// move the view; otherwise it is centered.
fn show_match(mirror: &mut PaneMirror, search: &mut Search, hits: &[Hit], found: Option<usize>) {
    search.current = None;
    search.count = Some(found.map_or((0, 0), |i| (hits.len() - i, hits.len())));
    let Some(hit) = found.map(|i| hits[i]) else {
        return;
    };
    let history = mirror.scrollback_len();
    let rows = mirror.screen().size().0.get();
    let top = history - mirror.scroll_offset();
    if !(top..top + usize::from(rows)).contains(&hit.line) {
        let top = hit.line.saturating_sub(usize::from(rows / 2));
        mirror.scroll_to(history.saturating_sub(top));
    }
    let row = hit.line - (history - mirror.scroll_offset());
    search.current = u16::try_from(row).ok().map(|row| (row, hit.col));
}

/// A sidebar drag in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidebarDrag {
    /// The agent being dragged.
    pub pane: PaneId,
    /// The agent whose place it would take if released now.
    pub over: Option<PaneId>,
}

/// A drag in the workspace bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceDrag {
    /// The workspace being dragged.
    pub workspace: WorkspaceId,
    /// The workspace whose place it would take if released now.
    pub over: Option<WorkspaceId>,
    /// Whether releasing opens its menu: it was already current when pressed
    /// and the pointer has not left its entry.
    menu: bool,
}

/// The sidebar's edge being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidebarResize {
    /// The widest this screen allows.
    pub max: u16,
    /// The width before the drag.
    pub start: u16,
}

/// How the sidebar (and `n`/`p`) order the panes of a workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarOrder {
    /// Creation order, in a flat list.
    Created,
    /// Agents that need you first, then working, starting, idle and exited.
    #[default]
    Attention,
}

/// A heading of the sidebar in [`SidebarOrder::Attention`], in the order shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SidebarGroup {
    /// Pinned by the user, whatever the state.
    Pinned,
    /// [`PaneInfo::needs_attention`].
    NeedsYou,
    /// Working or starting.
    Working,
    /// Idle or exited.
    Quiet,
}

impl SidebarGroup {
    pub fn of(info: &PaneInfo) -> Self {
        if info.needs_attention() {
            return SidebarGroup::NeedsYou;
        }
        match info.state {
            AgentState::Waiting => SidebarGroup::NeedsYou,
            AgentState::Working | AgentState::Starting => SidebarGroup::Working,
            AgentState::Idle | AgentState::Exited { .. } => SidebarGroup::Quiet,
        }
    }
}

/// How long a state change glows, in ticks of [`App::frame`].
pub const PULSE_FRAMES: usize = 12;

/// What a state change is announced as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PulseKind {
    Waiting,
    Done,
    Failed,
}

/// A state change that is still glowing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pulse {
    pub kind: PulseKind,
    /// The frame it started on.
    pub start: usize,
}

fn pulse_for(old: AgentState, new: AgentState) -> Option<PulseKind> {
    if old == new {
        return None;
    }
    match new {
        AgentState::Waiting => Some(PulseKind::Waiting),
        AgentState::Idle if matches!(old, AgentState::Working | AgentState::Starting) => {
            Some(PulseKind::Done)
        }
        AgentState::Exited {
            code: None | Some(0),
        } => Some(PulseKind::Done),
        AgentState::Exited { .. } => Some(PulseKind::Failed),
        _ => None,
    }
}

pub struct PaneEntry {
    pub info: PaneInfo,
    pub pulse: Option<Pulse>,
    pub mirror: PaneMirror,
    /// The group the sidebar shows the pane in; it may lag behind `info`.
    pub group: SidebarGroup,
    /// The board column of the pane's card; it lags the same way.
    pub column: Option<Column>,
}

impl PaneEntry {
    fn new(info: PaneInfo, size: Size) -> Self {
        PaneEntry {
            group: SidebarGroup::of(&info),
            column: Column::of(&info),
            info,
            pulse: None,
            mirror: PaneMirror::new(size),
        }
    }

    /// The heading the grouped sidebar lists the pane under.
    pub fn shown_group(&self) -> SidebarGroup {
        if self.info.pinned {
            SidebarGroup::Pinned
        } else {
            self.group
        }
    }

    /// The pulse at `frame` and how strong it still is, fading from 0.35.
    pub fn pulse_amount(&self, frame: usize) -> Option<(PulseKind, f32)> {
        let pulse = self.pulse?;
        let elapsed = frame.wrapping_sub(pulse.start);
        (elapsed < PULSE_FRAMES).then(|| {
            let left = 1.0 - elapsed as f32 / PULSE_FRAMES as f32;
            (pulse.kind, 0.35 * left)
        })
    }

    /// Moves the pane to the group and board column of its state: at once if
    /// it needs the user, otherwise once that state has held, so that short
    /// bursts move no rows.
    fn settle(&mut self, now_ms: u64) {
        let group = SidebarGroup::of(&self.info);
        let column = Column::of(&self.info);
        let held = now_ms.saturating_sub(self.info.state_since) >= GROUP_HOLD_MS;
        if held || group == SidebarGroup::NeedsYou {
            self.group = group;
        }
        if held || column == Some(Column::NeedsYou) {
            self.column = column;
        }
    }
}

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
    /// Columns of the workspace cards as last drawn; 0 when they can't show.
    pub workspace_cols: usize,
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
}

/// The message for a mouse event passed on to a program. Only a press can
/// answer an agent: the release may belong to the click that focused it.
fn mouse_input(kind: MouseEventKind, pane: PaneId, data: Vec<u8>) -> ClientMsg {
    match kind {
        MouseEventKind::Down(_) => ClientMsg::Input { pane, data },
        _ => ClientMsg::Pointer { pane, data },
    }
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
            workspace_cols: 0,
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
            sidebar_press: None,
            selection: None,
            search: None,
            mouse,
            nerd_font: false,
            animations: true,
            icons: IconSet::default(),
            saved_theme: Theme::default(),
        };
        if empty {
            app.open_spawn(0, None);
        }
        app
    }

    /// The colors to draw with: the highlighted preset while the theme picker
    /// is open, otherwise [`App::saved_theme`].
    pub fn theme(&self) -> Theme {
        let preview = match self.mode {
            Mode::ThemePick { selected } => Theme::presets().nth(selected),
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
        self.panes_of(self.current)
    }

    /// Like [`App::current_panes`], for workspace `ws`.
    fn panes_of(&self, ws: WorkspaceId) -> impl Iterator<Item = &PaneEntry> {
        let mut panes: Vec<&PaneEntry> = self
            .panes
            .iter()
            .filter(|p| p.info.workspace == ws)
            .collect();
        panes.sort_by_key(|p| (!p.info.pinned, p.info.order, p.info.id));
        panes.into_iter()
    }

    /// Whether the current workspace has no panes.
    pub fn workspace_empty(&self) -> bool {
        self.current_panes().next().is_none()
    }

    /// The panes of the current workspace in the order the sidebar shows them.
    pub fn sidebar_order(&self) -> Vec<PaneId> {
        self.sidebar_order_of(self.current)
    }

    fn sidebar_order_of(&self, ws: WorkspaceId) -> Vec<PaneId> {
        let mut ids: Vec<PaneId> = self.panes_of(ws).map(|p| p.info.id).collect();
        if self.sidebar_order == SidebarOrder::Attention {
            let waiting = self.waiting_by_age();
            let manual = ids.clone();
            let rank = |id: PaneId| {
                let group = self
                    .panes
                    .iter()
                    .find(|p| p.info.id == id)
                    .map(PaneEntry::shown_group);
                // Pins keep the manual order. A pane only held in `NeedsYou`
                // goes after the waiting ones.
                let order = if group == Some(SidebarGroup::Pinned) {
                    &manual
                } else {
                    &waiting
                };
                let at = order.iter().position(|&w| w == id);
                (group, at.unwrap_or(usize::MAX), id)
            };
            ids.sort_by_key(|&id| rank(id));
        }
        ids
    }

    /// [`App::sidebar_order`] split under the headings of the grouped sidebar;
    /// empty groups are left out.
    pub fn sidebar_groups(&self) -> Vec<(SidebarGroup, Vec<PaneId>)> {
        let mut groups: Vec<(SidebarGroup, Vec<PaneId>)> = Vec::new();
        for id in self.sidebar_order() {
            let Some(entry) = self.panes.iter().find(|p| p.info.id == id) else {
                continue;
            };
            let group = entry.shown_group();
            match groups.last_mut() {
                Some((last, ids)) if *last == group => ids.push(id),
                _ => groups.push((group, vec![id])),
            }
        }
        groups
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
        let view = View {
            focused: self.focused,
            zoomed: self.zoomed,
            splits: self.splits.take(),
        };
        self.views.insert(self.current, view);
        self.load_view(id);
    }

    /// Makes `id` the current workspace with its remembered focus, zoom and
    /// splits; a workspace seen for the first time shows its first pane.
    fn load_view(&mut self, id: WorkspaceId) {
        self.current = id;
        let view = self.views.remove(&id).unwrap_or_default();
        self.zoomed = view.zoomed;
        self.splits = self.restored_splits(id, view.splits);
        self.focused = self.splits.as_ref().and_then(|t| {
            view.focused
                .filter(|&f| t.contains(f))
                .or_else(|| t.leaves().first().copied())
        });
    }

    /// The splits workspace `id` comes back with: the `saved` ones while all
    /// their panes are still there, else its first pane.
    fn restored_splits(&self, id: WorkspaceId, saved: Option<Splits>) -> Option<Splits> {
        saved
            .filter(|t| t.leaves().iter().all(|&p| self.workspace_of(p) == Some(id)))
            .or_else(|| self.panes_of(id).next().map(|p| Splits::new(p.info.id)))
    }

    /// The splits workspace `id` shows, or would on switching to it; `None`
    /// when it has no panes.
    pub fn workspace_splits(&self, id: WorkspaceId) -> Option<Splits> {
        if id == self.current {
            return self.splits.clone();
        }
        let saved = self.views.get(&id).and_then(|v| v.splits.clone());
        self.restored_splits(id, saved)
    }

    /// The panes of workspace `id` that are in none of its splits, in sidebar
    /// order.
    pub fn workspace_hidden(&self, id: WorkspaceId) -> Vec<PaneId> {
        let shown = self
            .workspace_splits(id)
            .map(|t| t.leaves())
            .unwrap_or_default();
        let mut ids = self.sidebar_order_of(id);
        ids.retain(|p| !shown.contains(p));
        ids
    }

    /// Lines added and removed by the agents of workspace `id` together.
    pub fn workspace_changes(&self, id: WorkspaceId) -> (u32, u32) {
        self.panes_of(id)
            .filter_map(|p| p.info.changes)
            .fold((0, 0), |(added, removed), c| {
                (
                    added.saturating_add(c.insertions),
                    removed.saturating_add(c.deletions),
                )
            })
    }

    /// Puts `id` on screen and focuses it, switching to its workspace first
    /// when it is elsewhere. A pane that is already in a split is just
    /// focused; any other replaces the focused one, which keeps running.
    pub fn show(&mut self, id: PaneId) {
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
        let placed = match (self.splits.as_mut(), self.focused) {
            (Some(tree), _) if tree.contains(id) => true,
            (Some(tree), Some(at)) => tree.replace(at, id),
            _ => false,
        };
        if !placed {
            self.splits = Some(Splits::new(id));
        }
        self.focused = Some(id);
    }

    /// Like [`App::show`], but a pane that isn't on screen gets a new split of
    /// `at` instead of replacing the focused leaf. Falls back to `show` when
    /// `at` is no longer on screen.
    fn show_split(&mut self, id: PaneId, at: PaneId, dir: Dir) {
        if self.workspace_of(id).is_some_and(|ws| ws == self.current)
            && let Some(tree) = self.splits.as_mut()
            && !tree.contains(id)
            && tree.split(at, dir, id)
        {
            self.zoomed = false;
        }
        self.show(id);
    }

    /// The rows of the split picker: this workspace's agents that are not on
    /// screen, then one new agent per profile.
    pub fn split_choices(&self) -> Vec<SplitChoice> {
        let shown = self.splits.as_ref().map(Splits::leaves).unwrap_or_default();
        let hidden = self
            .panes
            .iter()
            .filter(|p| p.info.workspace == self.current && !shown.contains(&p.info.id))
            .map(|p| SplitChoice::Pane(p.info.id));
        hidden
            .chain((0..self.profiles.len()).map(SplitChoice::New))
            .collect()
    }

    #[cfg(test)]
    pub fn flash(&self) -> Option<&str> {
        let info = self.toasts.iter().find(|t| t.kind == ToastKind::Info);
        info.map(|t| t.text.as_str())
    }

    /// The width to lay the full sidebar out with, `None` for the rail.
    pub fn sidebar_cols(&self) -> Option<u16> {
        self.wide_sidebar.then_some(self.sidebar_width)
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

    fn set_flash(&mut self, msg: impl Into<String>) {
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

    /// Asks about the welcome screen's folder, once for as long as it stays.
    fn request_launch(&mut self) {
        if !self.workspace_empty() {
            self.launch = None;
            return;
        }
        let Some(cwd) = self.default_folder() else {
            self.launch = None;
            return;
        };
        if self.launch.as_ref().is_some_and(|l| l.cwd == cwd) {
            return;
        }
        self.queued.extend([
            Action::Send(ClientMsg::RepoInfo { cwd: cwd.clone() }),
            Action::Send(ClientMsg::GithubInfo { cwd: cwd.clone() }),
        ]);
        self.launch = Some(Launch {
            cwd,
            repo: None,
            github: None,
        });
    }

    /// Sends the Enters that pasted text is waiting for, once they are due.
    fn submit_review(&mut self) {
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending_enter)
            .into_iter()
            .partition(|(_, at, _)| at.elapsed() >= ENTER_DELAY);
        self.pending_enter = waiting;
        for (pane, _, what) in due {
            let refusal = match self.panes.iter().find(|p| p.info.id == pane) {
                Some(entry) => refuses_review(&entry.info),
                None => Some("the pane is gone"),
            };
            match refusal {
                Some(why) => self.set_flash(format!("{what} not submitted: {why}")),
                None => self.queued.push(Action::Send(ClientMsg::Input {
                    pane,
                    data: b"\r".to_vec(),
                })),
            }
        }
    }

    /// Pastes the diff's comments into its agent and leaves the review. A
    /// refusal keeps both.
    fn send_review(&mut self) -> Vec<Action> {
        let Some(pane) = self.diff.as_ref().map(|d| d.pane) else {
            return Vec::new();
        };
        let drafts = self.drafts.get(&pane).filter(|d| !d.is_empty());
        let Some(drafts) = drafts else {
            self.set_flash("no comments to send");
            return Vec::new();
        };
        let prompt = review::format_prompt(drafts);
        let Some(paste) = self.paste_to_agent(pane, &prompt, "review") else {
            return Vec::new();
        };
        // Only a shell is left without an Enter on the way.
        if !self.awaits_enter(pane) {
            self.set_flash("review pasted, press Enter to send");
        }
        self.drafts.remove(&pane);
        self.leave_review();
        vec![paste]
    }

    /// Pastes `text` into a pane's agent; the Enter follows from
    /// [`Self::tick`], except into a shell. `what` names the text if the Enter
    /// is refused. None after flashing a refusal.
    fn paste_to_agent(&mut self, pane: PaneId, text: &str, what: &'static str) -> Option<Action> {
        let Some(entry) = self.panes.iter().find(|p| p.info.id == pane) else {
            self.set_flash("can't send: the pane is gone");
            return None;
        };
        if let Some(why) = refuses_review(&entry.info) {
            self.set_flash(format!("can't send: {why}"));
            return None;
        }
        // Without it, every line of the text would be submitted on its own.
        if !entry.mirror.screen().bracketed_paste() {
            self.set_flash("can't send: the program doesn't accept pasted text");
            return None;
        }
        if !is_shell(&entry.info) {
            self.pending_enter.retain(|(to, ..)| *to != pane);
            self.pending_enter.push((pane, Instant::now(), what));
        }
        let data = format!("\x1b[200~{text}\x1b[201~").into_bytes();
        Some(Action::Send(ClientMsg::Input { pane, data }))
    }

    fn awaits_enter(&self, pane: PaneId) -> bool {
        self.pending_enter.iter().any(|(to, ..)| *to == pane)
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
        // The frozen screen no longer fits a resized pane.
        if self
            .selection
            .as_ref()
            .is_some_and(|sel| changed.iter().any(|s| s.pane == sel.pane()))
        {
            self.selection = None;
        }
        for s in &changed {
            self.sent_sizes.insert(s.pane, s.size);
        }
        Some(Action::Send(ClientMsg::Resize {
            default,
            panes: changed,
        }))
    }

    /// The size pane `id` was last asked to be; `None` before it was drawn.
    pub fn sent_size(&self, id: PaneId) -> Option<Size> {
        self.sent_sizes.get(&id).copied()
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

    /// Applies a pane update, notifying if an unfocused pane started waiting
    /// or its pull request got into trouble.
    fn update(&mut self, info: PaneInfo) {
        let id = info.id;
        let (frame, animations) = (self.frame, self.animations);
        let Some(e) = self.entry_mut(id) else {
            return;
        };
        if animations && let Some(kind) = pulse_for(e.info.state, info.state) {
            e.pulse = Some(Pulse { kind, start: frame });
        }
        let started_waiting = !e.info.state.needs_attention() && info.state.needs_attention();
        let was_exited = matches!(e.info.state, AgentState::Exited { .. });
        let before = e.info.pr_status;
        let trouble = info
            .pr_status
            .and_then(|status| status.new_trouble(before.as_ref()));
        e.info = info;
        e.settle(octo_protocol::now_ms());
        if self.focused == Some(id) {
            return;
        }
        let cooling = self
            .notified
            .get(&id)
            .is_some_and(|at| at.elapsed() < NOTIFY_COOLDOWN);
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == id) else {
            return;
        };
        // Trouble appears once, so it needs no cooldown.
        let (body, kind) = if started_waiting && !cooling {
            self.notified.insert(id, Instant::now());
            (format!("{} is waiting", info.name), ToastKind::Waiting)
        } else if let (Some(trouble), Some(pr)) = (trouble, &info.pr) {
            let what = match trouble {
                PrTrouble::ChecksFailed => "CI failed",
                PrTrouble::ChangesRequested => "changes requested",
            };
            let body = format!("{}: {what} on PR #{}", info.name, pr.number);
            (body, ToastKind::Warn)
        } else {
            // An exit is only shown in octo: it sends no desktop notification.
            let exit = match info.state {
                AgentState::Exited { code } if !was_exited => Some(code),
                _ => None,
            };
            let name = info.name.clone();
            match exit {
                Some(None | Some(0)) => {
                    self.toast(format!("{name} finished"), ToastKind::Done, Some(id));
                }
                Some(Some(code)) => {
                    let text = format!("{name} failed (exit {code})");
                    self.toast(text, ToastKind::Failed, Some(id));
                }
                None => {}
            }
            return;
        };
        self.toast(body.clone(), kind, Some(id));
        self.queued.push(Action::Notify {
            title: "octo".into(),
            body,
        });
    }

    /// The link to the daemon is down: nothing but detaching works until
    /// [`App::resync`].
    pub fn go_offline(&mut self, why: String) {
        // Called again for each failed retry, which must not forget a prefix.
        if self.offline.is_none() {
            self.offline_prefix = self.mode == Mode::Prefix;
            if self.offline_prefix {
                self.mode = Mode::Normal;
            }
        }
        self.offline = Some(why);
        // The mouse events that would end these are ignored from now on.
        self.selection = None;
        self.drag = None;
        self.sidebar_drag = None;
        self.workspace_drag = None;
    }

    /// Catches up with the daemon after reconnecting, keeping what is only
    /// known here. The screens follow as snapshots.
    pub fn resync(&mut self, welcome: Welcome) {
        self.offline = None;
        self.offline_prefix = false;
        // Answers to what was asked before the drop will never come.
        self.sent_sizes.clear();
        self.sent_default = None;
        self.pending_workspace = None;
        self.awaiting_workspace = false;
        self.pending_focus = None;
        self.pending_split = None;
        // The paste may not have arrived, so its Enter must not follow.
        self.pending_enter.clear();
        self.sent_spawns.clear();
        self.launch = None;
        if self.issues.as_ref().is_some_and(IssuePicker::loading) {
            self.close_issues();
        }

        self.server_version = welcome.server_version;
        self.profiles = welcome.profiles;
        if welcome.away.is_some() {
            self.away = welcome.away;
        }
        let gone: Vec<WorkspaceId> = self
            .workspaces
            .iter()
            .map(|w| w.id)
            .filter(|&id| welcome.workspaces.iter().all(|w| w.id != id))
            .collect();
        for info in welcome.workspaces {
            self.on_server(ServerMsg::WorkspaceUpdated(info));
        }
        self.on_server(ServerMsg::Panes(welcome.panes));
        for workspace in gone {
            self.on_server(ServerMsg::WorkspaceRemoved { workspace });
        }
    }

    pub fn on_server(&mut self, msg: ServerMsg) {
        let selected = match self.mode {
            Mode::Overview { selected } => self.overview_order().get(selected).copied(),
            _ => None,
        };
        let file = match self.mode {
            Mode::Files { selected } => self.file_rows().into_iter().nth(selected),
            _ => None,
        };
        self.apply(msg);
        // Nor another file selected.
        if let Some(file) = file {
            self.files_select(&file);
        }
        // A change of order must not leave another card selected.
        if let Some(id) = selected {
            self.overview_select(id);
        }
        if !matches!(self.mode, Mode::Overview { .. }) {
            self.reply = None;
        }
        // A pane that lost the focus, was removed or got covered by the diff
        // is no longer being selected in.
        let covered = self.diff.is_some() || self.pr_preview.is_some() || self.catch_up.is_some();
        let focused = self.focused;
        if self
            .selection
            .as_ref()
            .is_some_and(|s| covered || focused != Some(s.pane()))
        {
            self.selection = None;
        }
    }

    fn apply(&mut self, msg: ServerMsg) {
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
                if self.focused == Some(pane) {
                    self.forget_match();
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
                self.sent_spawns.pop_front();
                if self.panes.iter().any(|p| p.info.id == pane) {
                    self.show_new(pane);
                } else {
                    self.pending_focus = Some(pane);
                }
            }
            ServerMsg::Error { message } => {
                // While the picker waits, the error is taken to be its own.
                if self.mode == Mode::Issues
                    && self.issues.as_ref().is_some_and(IssuePicker::loading)
                {
                    self.close_issues();
                } else {
                    self.pending_split = None;
                    self.reopen_spawn();
                }
                self.set_flash(message);
            }
            ServerMsg::Notice { message } => self.set_flash(message),
            ServerMsg::MergeConflict { pane, files } => {
                self.offer(Pending::Update(pane), pane, &files, "merge");
            }
            ServerMsg::UpdateConflict { pane, files } => {
                // The pane's update may arrive later than this.
                if let Some(e) = self.entry_mut(pane) {
                    let base = e.info.base.get_or_insert_with(|| BaseStatus {
                        branch: "the base branch".to_owned(),
                        behind: 0,
                        conflicts: Vec::new(),
                    });
                    base.conflicts.clone_from(&files);
                }
                self.offer(Pending::Resolve(pane), pane, &files, "update");
            }
            ServerMsg::Diff {
                pane,
                text,
                truncated,
            } => self.open_diff(pane, &text, truncated),
            ServerMsg::WorkspaceAdded(info) | ServerMsg::WorkspaceUpdated(info) => {
                let id = info.id;
                match self.workspaces.iter_mut().find(|w| w.id == id) {
                    Some(w) => *w = info,
                    None => self.workspaces.push(info),
                }
                // A move changes the order of workspaces already listed.
                self.workspaces.sort_by_key(|w| (w.order, w.id));
                if self.pending_workspace == Some(id) {
                    self.pending_workspace = None;
                    self.open_new_workspace(id);
                }
            }
            ServerMsg::WorkspaceRemoved { workspace } => {
                self.workspaces.retain(|w| w.id != workspace);
                self.views.remove(&workspace);
                // The menu hangs off the bar entry: close it when either goes.
                if let Mode::Menu {
                    on: MenuFor::Workspace(ws),
                    ..
                } = self.mode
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
                if self.mode
                    == (Mode::Navigator {
                        selected: NavRow::Workspace(workspace),
                    })
                {
                    self.mode = Mode::Navigator {
                        selected: NavRow::Workspace(self.current),
                    };
                }
                if let Mode::WorkspaceCards { selected } = self.mode {
                    let selected = if selected == workspace {
                        self.current
                    } else {
                        selected
                    };
                    self.mode = if self.workspaces.len() < 2 {
                        Mode::Navigator {
                            selected: NavRow::Workspace(selected),
                        }
                    } else {
                        Mode::WorkspaceCards { selected }
                    };
                }
            }
            ServerMsg::Welcome { .. }
            | ServerMsg::Ok
            | ServerMsg::Waited(_)
            | ServerMsg::Captured { .. } => {}
            ServerMsg::Issues { issues } => {
                // A reply to a picker that is gone is dropped.
                if let Some(picker) = self.issues.as_mut() {
                    picker.set_issues(issues);
                }
            }
            ServerMsg::Web(status) => self.web = Some(status),
            ServerMsg::UpdateAvailable { latest } => {
                // This client may already be newer than the daemon.
                if version::is_newer(&latest, env!("CARGO_PKG_VERSION")) {
                    self.latest_version = Some(latest);
                }
            }
            ServerMsg::PrFeedback { pane, feedback } => self.open_pr_preview(pane, &feedback),
            ServerMsg::CatchUp { pane, catch_up } => self.open_catch_up(pane, catch_up),
            ServerMsg::RepoInfo { cwd, info } => {
                if let Some(launch) = self.launch.as_mut().filter(|l| l.cwd == cwd) {
                    launch.repo = Some(info);
                }
            }
            ServerMsg::GithubInfo { cwd, status } => {
                if let Some(launch) = self.launch.as_mut().filter(|l| l.cwd == cwd) {
                    launch.github = Some(status);
                }
            }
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

    /// Shows a diff we asked for, unless the user has since moved on. A newer
    /// diff of the one on screen keeps the cursor where it was.
    fn open_diff(&mut self, pane: PaneId, text: &str, truncated: bool) {
        let shown = self.diff.as_ref().filter(|d| d.pane == pane);
        let wanted = match self.mode {
            Mode::Normal => true,
            Mode::Diff => shown.is_some(),
            _ => false,
        };
        if !wanted || self.focused != Some(pane) {
            return;
        }
        let at = shown.map(|d| (d.cursor, d.offset, d.split));
        let lines = text.lines().map(str::to_owned).collect();
        let mut diff = DiffView::new(pane, lines, truncated);
        if self.diff_highlight {
            diff.tokens = highlight::highlight(&diff.parsed, &diff.lines);
        }
        let size = self.focused_size();
        let page = usize::from(size.rows.max(1));
        diff.split = match (at, self.diff_split) {
            (Some((_, _, split)), _) => split,
            (None, DiffSplit::On) => true,
            (None, DiffSplit::Off) => false,
            (None, DiffSplit::Auto) => {
                let tile = Rect::new(0, 0, size.cols, size.rows);
                crate::view::diff_areas(self, &diff, tile).1.width >= SPLIT_FROM
            }
        };
        diff.visible = diff.shown_rows();
        // A mark is only good for the changes it was made on.
        if let Some(marks) = self.viewed.get_mut(&pane) {
            marks.retain(|path, print| {
                let mut files = diff.parsed.files.iter();
                files.any(|f| f.path == *path && f.fingerprint == *print)
            });
            diff.set_viewed(marked(marks, &diff.parsed), page);
        }
        if let Some((cursor, offset, _)) = at {
            diff.offset = offset;
            diff.move_to(cursor, page);
        }
        if let Some(drafts) = self.drafts.get_mut(&pane) {
            review::reanchor(drafts, &diff.parsed, &diff.lines);
        }
        self.diff = Some(diff);
        self.mode = Mode::Diff;
    }

    /// Brings back the form of a start that failed, unless the user is busy
    /// with something else. The error doesn't say which request it answers,
    /// so the oldest start still pending is taken to be it.
    fn reopen_spawn(&mut self) {
        let Some(form) = self.sent_spawns.pop_front() else {
            return;
        };
        // A folder that Ctrl-N left in place was not typed since.
        let blank = |f: &SpawnForm| {
            f.task.is_empty() && f.name.is_none() && (f.folder.is_none() || f.folder == form.folder)
        };
        if self.mode == Mode::Normal || self.spawn.as_ref().is_some_and(blank) {
            self.spawn = Some(form);
            self.mode = Mode::Spawn;
        }
    }

    /// Shows an agent we spawned, in the split the picker asked for if any.
    fn show_new(&mut self, id: PaneId) {
        match self.pending_split.take() {
            Some((at, dir)) => self.show_split(id, at, dir),
            None => self.show(id),
        }
    }

    /// Shows the feedback we asked for, unless the user has since moved on.
    fn open_pr_preview(&mut self, pane: PaneId, feedback: &PrFeedback) {
        if feedback.failures.is_empty() && feedback.reviews.is_empty() {
            self.set_flash("no failed check or review comment to send");
            return;
        }
        if self.mode != Mode::Normal || self.focused != Some(pane) {
            return;
        }
        let Some(pr) = self.focused_entry().and_then(|e| e.info.pr.as_ref()) else {
            return;
        };
        self.pr_preview = Some(PrPreview {
            pane,
            number: pr.number,
            text: review::pr_prompt(pr, feedback),
            scroll: 0,
        });
        self.mode = Mode::PrPreview;
    }

    fn scroll_pr_preview(&mut self, delta: isize) {
        let (cols, rows) = self.preview_size;
        if let Some(preview) = &mut self.pr_preview {
            let last = review::wrap(&preview.text, cols.into())
                .len()
                .saturating_sub(rows.into());
            preview.scroll = preview
                .scroll
                .min(last)
                .saturating_add_signed(delta)
                .min(last);
        }
    }

    fn on_key_pr_preview(&mut self, key: KeyEvent) -> Vec<Action> {
        let page = isize::try_from(self.preview_size.1.max(1)).unwrap_or(1);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.leave_review(),
            KeyCode::Enter => return self.send_pr_preview(),
            KeyCode::Down | KeyCode::Char('j') => self.scroll_pr_preview(1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_pr_preview(-1),
            KeyCode::PageDown => self.scroll_pr_preview(page),
            KeyCode::PageUp => self.scroll_pr_preview(-page),
            KeyCode::Home | KeyCode::Char('g') => self.scroll_pr_preview(isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.scroll_pr_preview(isize::MAX),
            _ => {}
        }
        Vec::new()
    }

    /// Shows the summary we asked for, unless the user has since moved on.
    fn open_catch_up(&mut self, pane: PaneId, data: CatchUp) {
        if self.mode != Mode::Normal || self.focused != Some(pane) {
            return;
        }
        self.catch_up = Some(CatchUpView {
            pane,
            data,
            scroll: 0,
        });
        self.mode = Mode::CatchUp;
    }

    fn scroll_catch_up(&mut self, delta: isize) {
        let (cols, rows) = self.preview_size;
        let Some(view) = &self.catch_up else {
            return;
        };
        let Some(entry) = self.panes.iter().find(|p| p.info.id == view.pane) else {
            return;
        };
        let last = catch_up::rows(&view.data, &entry.info, cols.into())
            .len()
            .saturating_sub(rows.into());
        if let Some(view) = &mut self.catch_up {
            view.scroll = view.scroll.min(last).saturating_add_signed(delta).min(last);
        }
    }

    fn on_key_catch_up(&mut self, key: KeyEvent) -> Vec<Action> {
        let page = isize::try_from(self.preview_size.1.max(1)).unwrap_or(1);
        match key.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => self.leave_review(),
            KeyCode::Down | KeyCode::Char('j') => self.scroll_catch_up(1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_catch_up(-1),
            KeyCode::PageDown => self.scroll_catch_up(page),
            KeyCode::PageUp => self.scroll_catch_up(-page),
            KeyCode::Home | KeyCode::Char('g') => self.scroll_catch_up(isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.scroll_catch_up(isize::MAX),
            _ => {}
        }
        Vec::new()
    }

    fn web_on(&self) -> bool {
        self.web.as_ref().is_some_and(|w| w.enabled)
    }

    fn pair_msg(&self) -> Action {
        Action::Send(ClientMsg::WebPair {
            reply: self.pair_reply,
        })
    }

    fn close_phone_view(&mut self) -> Vec<Action> {
        self.mode = Mode::Normal;
        vec![Action::Send(ClientMsg::WebCancelPair)]
    }

    fn on_key_phone_view(&mut self, key: KeyEvent) -> Vec<Action> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return self.close_phone_view(),
            KeyCode::Char('t') => {
                if self.web_on() {
                    return vec![Action::Send(ClientMsg::SetWeb { enabled: false })];
                }
                return vec![
                    Action::Send(ClientMsg::SetWeb { enabled: true }),
                    self.pair_msg(),
                ];
            }
            KeyCode::Char('n') if self.web_on() => return vec![self.pair_msg()],
            KeyCode::Char('r') if self.web_on() && self.web.as_ref().is_some_and(|w| w.reply) => {
                self.pair_reply = !self.pair_reply;
                return vec![self.pair_msg()];
            }
            KeyCode::Char('d') => self.mode = Mode::PhoneDevices { selected: 0 },
            _ => {}
        }
        Vec::new()
    }

    fn on_key_phone_devices(&mut self, key: KeyEvent, selected: usize) -> Vec<Action> {
        let devices = self.web.as_ref().map_or(&[][..], |w| &w.devices[..]);
        let last = devices.len().saturating_sub(1);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::PhoneView,
            KeyCode::Down | KeyCode::Char('j') => {
                self.mode = Mode::PhoneDevices {
                    selected: selected.saturating_add(1).min(last),
                };
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.mode = Mode::PhoneDevices {
                    selected: selected.saturating_sub(1),
                };
            }
            KeyCode::Char('x') => {
                if let Some(d) = devices.get(selected) {
                    let id = Some(d.id.clone());
                    self.mode = Mode::PhoneDevices {
                        selected: selected.min(last.saturating_sub(1)),
                    };
                    return vec![Action::Send(ClientMsg::WebRevoke { id })];
                }
            }
            KeyCode::Char('X') => {
                self.mode = Mode::PhoneDevices { selected: 0 };
                return vec![Action::Send(ClientMsg::WebRevoke { id: None })];
            }
            _ => {}
        }
        Vec::new()
    }

    fn on_key_help(&mut self, key: KeyEvent, scroll: usize) -> Vec<Action> {
        let page = isize::try_from(self.help_bounds.1.max(1)).unwrap_or(1);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | '?') => self.mode = Mode::Normal,
            KeyCode::Down | KeyCode::Char('j') => self.scroll_help(scroll, 1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_help(scroll, -1),
            KeyCode::PageDown => self.scroll_help(scroll, page),
            KeyCode::PageUp => self.scroll_help(scroll, -page),
            KeyCode::Home | KeyCode::Char('g') => self.scroll_help(scroll, isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.scroll_help(scroll, isize::MAX),
            _ => {}
        }
        Vec::new()
    }

    fn scroll_help(&mut self, scroll: usize, delta: isize) {
        let last = self.help_bounds.0;
        self.mode = Mode::Help {
            scroll: scroll.min(last).saturating_add_signed(delta).min(last),
        };
    }

    /// Pastes the previewed text into its agent. A refusal keeps the preview.
    fn send_pr_preview(&mut self) -> Vec<Action> {
        let Some(preview) = self.pr_preview.take() else {
            return Vec::new();
        };
        let Some(paste) = self.paste_to_agent(preview.pane, &preview.text, "PR feedback") else {
            self.pr_preview = Some(preview);
            return Vec::new();
        };
        if !self.awaits_enter(preview.pane) {
            self.set_flash("PR feedback pasted, press Enter to send");
        }
        self.leave_review();
        vec![paste]
    }

    /// Acts on the focused pane's pull request: fetches what is wrong with it,
    /// offers to clean up after a merge, or else says where it stands.
    fn follow_up_pr(&mut self) -> Vec<Action> {
        let Some(entry) = self.focused_entry() else {
            return Vec::new();
        };
        let pane = entry.info.id;
        let status = entry.info.pr_status;
        let Some(number) = entry.info.pr.as_ref().map(|pr| pr.number) else {
            self.set_flash("this agent has no pull request");
            return Vec::new();
        };
        if status.and_then(|s| s.trouble()).is_some() {
            self.set_flash("fetching PR feedback…");
            return vec![Action::Send(ClientMsg::PrFeedback { pane })];
        }
        if status.is_some_and(|s| s.state == PrState::Merged) {
            self.mode = Mode::Confirm(Pending::CleanUpPr(pane));
            return Vec::new();
        }
        let state = match status {
            None => "status not known yet",
            Some(s) => match (s.state, s.checks) {
                // Handled above.
                (PrState::Merged, _) => "merged",
                (PrState::Closed, _) => "closed",
                (PrState::Open, PrChecks::Pending) => "checks pending",
                (PrState::Open, _) if s.approved => "approved",
                (PrState::Open, PrChecks::Passing) => "checks passing",
                (PrState::Open, _) => "open",
            },
        };
        self.set_flash(format!("PR #{number}: {state}"));
        Vec::new()
    }

    /// The pane the diff view, a dialog or the confirmation prompt is about.
    fn reviewed_pane(&self) -> Option<PaneId> {
        match self.mode {
            Mode::Diff | Mode::Prompt(PromptFor::Comment) => self.diff.as_ref().map(|d| d.pane),
            Mode::Prompt(PromptFor::PullRequest(pane)) => Some(pane),
            Mode::Confirm(pending) => pending.pane(),
            Mode::PrPreview => self.pr_preview.as_ref().map(|p| p.pane),
            Mode::CatchUp => self.catch_up.as_ref().map(|c| c.pane),
            _ => None,
        }
    }

    fn leave_review(&mut self) {
        self.mode = Mode::Normal;
        self.diff = None;
        self.pr_preview = None;
        self.catch_up = None;
    }

    fn upsert(&mut self, info: PaneInfo) {
        let id = info.id;
        if let Some(e) = self.entry_mut(id) {
            e.info = info;
            e.settle(octo_protocol::now_ms());
        } else {
            let size = self.sent_default.unwrap_or(Size::DEFAULT);
            let pos = self.panes.partition_point(|p| p.info.id < id);
            self.panes.insert(pos, PaneEntry::new(info, size));
        }
        let here = self.workspace_of(id) == Some(self.current);
        if self.pending_focus == Some(id) {
            self.pending_focus = None;
            self.show_new(id);
        } else if self.focused.is_none() && here {
            self.show(id);
        }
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
        if self.reply.as_ref().is_some_and(|r| r.pane == id) {
            let name = self.panes[pos].info.name.clone();
            self.close_reply();
            self.set_flash(format!("{name} is gone, reply dropped"));
        }
        if matches!(self.mode, Mode::Menu { on: MenuFor::Pane { pane, .. }, .. } if pane == id) {
            self.mode = Mode::Normal;
        }
        let here = self.focused_index().filter(|_| self.focused == Some(id));
        let removed = self.panes.remove(pos);
        if self.mode
            == (Mode::Navigator {
                selected: NavRow::Pane(id),
            })
        {
            self.mode = Mode::Navigator {
                selected: NavRow::Workspace(removed.info.workspace),
            };
        }
        self.notified.remove(&id);
        self.drafts.remove(&id);
        self.viewed.remove(&id);
        self.sent_sizes.remove(&id);
        self.prune_views(id);
        if self.splits.as_ref().is_some_and(|t| t.contains(id))
            && let Some(tree) = self.splits.take()
        {
            let (rest, sibling) = tree.remove(id);
            self.splits = rest;
            if self.focused == Some(id) {
                self.focused = sibling;
            }
        }
        if let Some(at) = here
            && self.splits.is_none()
        {
            // The only split: fall back to the sidebar neighbour.
            let ids: Vec<PaneId> = self.current_panes().map(|p| p.info.id).collect();
            self.focused = ids.get(at.min(ids.len().saturating_sub(1))).copied();
            self.splits = self.focused.map(Splits::new);
        }
        if let Mode::Overview { selected } = self.mode {
            let last = self.panes.len().saturating_sub(1);
            self.mode = Mode::Overview {
                selected: selected.min(last),
            };
        }
    }

    /// Drops pane `id` from the trees saved for workspaces that are not on
    /// screen, so none keeps a dead leaf.
    fn prune_views(&mut self, id: PaneId) {
        let others: Vec<(WorkspaceId, Option<PaneId>)> = self
            .views
            .iter()
            .filter(|(_, v)| v.splits.as_ref().is_some_and(|t| t.contains(id)))
            .map(|(&w, _)| {
                let first = self
                    .panes
                    .iter()
                    .find(|p| p.info.workspace == w)
                    .map(|p| p.info.id);
                (w, first)
            })
            .collect();
        for (w, first) in others {
            let Some(view) = self.views.get_mut(&w) else {
                continue;
            };
            let (rest, sibling) = view.splits.take().map_or((None, None), |t| t.remove(id));
            // Last leaf gone: fall back to another pane of that workspace.
            view.splits = rest.or_else(|| first.map(Splits::new));
            if view.focused == Some(id) {
                view.focused = sibling.or(first);
            }
        }
    }

    /// File view rows, those of a workspace together and in the bar's order.
    pub fn file_rows(&self) -> Vec<FileRow> {
        let panes = self.panes.iter().map(|p| &p.info);
        let mut rows = files::rows(panes, octo_protocol::now_ms());
        rows.sort_by_key(|row| self.workspaces.iter().position(|w| w.id == row.workspace));
        rows
    }

    /// Selects `file` in the file view, if it is open and still lists it.
    fn files_select(&mut self, file: &FileRow) {
        if !matches!(self.mode, Mode::Files { .. }) {
            return;
        }
        let found = self
            .file_rows()
            .iter()
            .position(|r| r.workspace == file.workspace && r.path == file.path);
        if let Some(selected) = found {
            self.mode = Mode::Files { selected };
        }
    }

    fn on_key_board(&mut self, key: KeyEvent, selected: Option<PaneId>) -> Vec<Action> {
        let selected = self.board_selected(selected);
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.board_move(selected, 0, 1),
            KeyCode::Up | KeyCode::Char('k') => self.board_move(selected, 0, -1),
            KeyCode::Left | KeyCode::Char('h') => self.board_move(selected, -1, 0),
            KeyCode::Right | KeyCode::Char('l') => self.board_move(selected, 1, 0),
            KeyCode::Enter => {
                if let Some(id) = selected {
                    self.show(id);
                    self.mode = Mode::Normal;
                }
            }
            KeyCode::Char(stage @ ('v' | 'm' | 'P' | 'f')) => {
                if let Some(id) = selected {
                    return self.board_stage(id, stage);
                }
            }
            KeyCode::Esc | KeyCode::Char('q' | 'B') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    /// Selects the card `across` non-empty columns and `down` rows away.
    fn board_move(&mut self, selected: Option<PaneId>, across: isize, down: isize) {
        let columns = self.board_columns();
        let Some((mut column, mut row)) = columns.iter().enumerate().find_map(|(c, cards)| {
            let row = cards.iter().position(|&id| Some(id) == selected)?;
            Some((c, row))
        }) else {
            return;
        };
        if across != 0 {
            let filled = |c: &usize| !columns[*c].is_empty();
            let next = if across < 0 {
                (0..column).rev().find(filled)
            } else {
                (column + 1..columns.len()).find(filled)
            };
            column = next.unwrap_or(column);
        }
        row = row
            .saturating_add_signed(down)
            .min(columns[column].len() - 1);
        self.mode = Mode::Board {
            selected: Some(columns[column][row]),
        };
    }

    /// Runs the stage key `stage` on the agent of a card, leaving the board,
    /// unless the agent lacks what it acts on.
    fn board_stage(&mut self, id: PaneId, stage: char) -> Vec<Action> {
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == id) else {
            return Vec::new();
        };
        let (command, refusal) = match stage {
            'f' => (
                Command::FollowUp,
                info.pr
                    .is_none()
                    .then_some("this agent has no pull request"),
            ),
            _ => (
                match stage {
                    'v' => Command::Diff,
                    'm' => Command::Merge,
                    _ => Command::PullRequest,
                },
                info.branch
                    .is_none()
                    .then_some("this agent has no worktree"),
            ),
        };
        if let Some(refusal) = refusal {
            self.set_flash(refusal);
            return Vec::new();
        }
        self.show(id);
        self.mode = Mode::Normal;
        self.run_command(command)
    }

    fn on_key_files(&mut self, key: KeyEvent, selected: usize) -> Vec<Action> {
        let rows = self.file_rows();
        let last = rows.len().saturating_sub(1);
        // Rows age out, which can leave the selection past the end.
        let selected = selected.min(last);
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.files_move(selected, 1),
            KeyCode::Up | KeyCode::Char('k') => self.files_move(selected, -1),
            KeyCode::Enter => {
                if let Some(&(id, _)) = rows.get(selected).and_then(|r| r.agents.first()) {
                    self.show(id);
                }
                self.mode = Mode::Normal;
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('F') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    fn files_move(&mut self, selected: usize, by: isize) {
        let last = self.file_rows().len().saturating_sub(1);
        self.mode = Mode::Files {
            selected: selected.saturating_add_signed(by).min(last),
        };
    }

    /// The cards of each board column, the longest in its state first.
    pub fn board_columns(&self) -> [Vec<PaneId>; 5] {
        Column::ALL.map(|column| {
            let mut cards: Vec<_> = self
                .panes
                .iter()
                .filter(|p| p.column == Some(column))
                .map(|p| (p.info.state_since, p.info.id))
                .collect();
            cards.sort_unstable_by_key(|&(since, id)| (since, id.0));
            cards.into_iter().map(|(_, id)| id).collect()
        })
    }

    /// How many agents have no card on the board: idle ones, then exited.
    pub fn board_quiet(&self) -> (usize, usize) {
        let (exited, idle): (Vec<_>, Vec<_>) = self
            .panes
            .iter()
            .filter(|p| p.column.is_none() && !is_shell(&p.info))
            .partition(|p| p.info.state.is_exited());
        (idle.len(), exited.len())
    }

    /// The card selected on the board: `selected` while it has one, else the
    /// first card.
    pub fn board_selected(&self, selected: Option<PaneId>) -> Option<PaneId> {
        let columns = self.board_columns();
        let mut cards = columns.iter().flatten().copied();
        selected
            .filter(|&id| columns.iter().flatten().any(|&c| c == id))
            .or_else(|| cards.next())
    }

    /// The rows of the away list, as things stand now.
    pub fn away_rows(&self) -> Vec<AwayRow> {
        let Some(digest) = &self.away else {
            return Vec::new();
        };
        let panes: Vec<PaneInfo> = self.panes.iter().map(|p| p.info.clone()).collect();
        away::rows(digest, &panes)
    }

    /// Shows the away list at startup, if the user was gone for at least
    /// `min` minutes; 0 never shows it.
    pub fn open_away_at_startup(&mut self, min: u32) {
        let long_enough = self
            .away
            .as_ref()
            .is_some_and(|d| min > 0 && d.away_ms >= u64::from(min) * 60_000);
        if long_enough && self.mode == Mode::Normal && !self.away_rows().is_empty() {
            self.mode = Mode::Away { selected: 0 };
        }
    }

    fn on_key_away(&mut self, key: KeyEvent, selected: usize) -> Vec<Action> {
        let rows = self.away_rows();
        // Rows can go, which can leave the selection past the end.
        let selected = selected.min(rows.len().saturating_sub(1));
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.away_move(selected, 1),
            KeyCode::Up | KeyCode::Char('k') => self.away_move(selected, -1),
            KeyCode::Enter => {
                if let Some(row) = rows.get(selected) {
                    self.show(row.pane);
                }
                self.mode = Mode::Normal;
            }
            KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    fn away_move(&mut self, selected: usize, by: isize) {
        let last = self.away_rows().len().saturating_sub(1);
        self.mode = Mode::Away {
            selected: selected.saturating_add_signed(by).min(last),
        };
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

    /// Selects pane `id` in the overview, if it is open and lists that pane.
    fn overview_select(&mut self, id: PaneId) {
        if !matches!(self.mode, Mode::Overview { .. }) {
            return;
        }
        if let Some(selected) = self.overview_order().iter().position(|&p| p == id) {
            self.mode = Mode::Overview { selected };
        }
    }

    fn on_key_overview(&mut self, key: KeyEvent, selected: usize) -> Vec<Action> {
        let order = self.overview_order();
        let last = order.len().saturating_sub(1);
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.overview_move_rows(selected, 1),
            KeyCode::Up | KeyCode::Char('k') => self.overview_move_rows(selected, -1),
            KeyCode::Right | KeyCode::Char('l') => {
                self.mode = Mode::Overview {
                    selected: (selected + 1).min(last),
                };
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.mode = Mode::Overview {
                    selected: selected.saturating_sub(1).min(last),
                };
            }
            KeyCode::Enter => {
                if let Some(&id) = order.get(selected) {
                    self.show(id);
                }
                self.mode = Mode::Normal;
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('o') => self.mode = Mode::Normal,
            KeyCode::Char('r') => {
                if let Some(&id) = order.get(selected) {
                    self.open_reply(id);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Opens a reply to pane `id`, or flashes why it can't have one.
    fn open_reply(&mut self, id: PaneId) {
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == id) else {
            return;
        };
        let asking = info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::Permission);
        let kind = if info.state == AgentState::Working {
            ReplyKind::Queue
        } else if asking {
            ReplyKind::Keys
        } else {
            ReplyKind::Text
        };
        let refusal = if is_shell(info) {
            Some("it is a shell")
        } else if info.state.is_exited() {
            Some("the agent has exited")
        } else if kind == ReplyKind::Keys && self.overview_cols == 0 {
            Some("the list doesn't show the prompt")
        } else {
            None
        };
        if let Some(why) = refusal {
            self.set_flash(format!("can't reply: {why}"));
            return;
        }
        self.start_reply(id, kind);
    }

    fn start_reply(&mut self, id: PaneId, kind: ReplyKind) {
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == id) else {
            return;
        };
        self.reply = Some(Reply {
            pane: id,
            kind,
            since: info.state_since,
            activity: info.activity.clone(),
        });
        self.input.clear();
    }

    /// Opens the box queueing a prompt for pane `id`, on its overview card.
    fn open_queue(&mut self, id: PaneId) {
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == id) else {
            return;
        };
        let refusal = if is_shell(info) {
            Some("it is a shell")
        } else if info.state.is_exited() {
            Some("the agent has exited")
        } else {
            None
        };
        if let Some(why) = refusal {
            self.set_flash(format!("can't queue: {why}"));
            return;
        }
        let selected = self.overview_order().iter().position(|&p| p == id);
        self.mode = Mode::Overview {
            selected: selected.unwrap_or(0),
        };
        self.start_reply(id, ReplyKind::Queue);
    }

    fn close_reply(&mut self) {
        self.reply = None;
        self.input.clear();
    }

    fn on_key_reply(&mut self, key: KeyEvent) -> Vec<Action> {
        let Some(kind) = self.reply.as_ref().map(|r| r.kind) else {
            return Vec::new();
        };
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match (kind, key.code) {
            (_, KeyCode::Esc) => self.close_reply(),
            (ReplyKind::Text, KeyCode::Enter) => return self.send_reply_text(),
            (ReplyKind::Queue, KeyCode::Enter) => return self.send_reply_queue(),
            (ReplyKind::Text | ReplyKind::Queue, KeyCode::Backspace) => {
                self.input.pop();
            }
            (ReplyKind::Text | ReplyKind::Queue, KeyCode::Char(c)) if plain => self.input.push(c),
            (ReplyKind::Keys, KeyCode::Char(c @ ('1' | '2' | '3'))) if plain => {
                return self.send_reply_key(c as u8);
            }
            // Deny: Esc itself only cancels the reply.
            (ReplyKind::Keys, KeyCode::Char('d')) if plain => return self.send_reply_key(0x1b),
            _ => {}
        }
        Vec::new()
    }

    /// Pastes the typed reply and moves on. A refusal keeps the box and its
    /// text.
    fn send_reply_text(&mut self) -> Vec<Action> {
        if self.input.trim().is_empty() {
            return Vec::new();
        }
        let Some(reply) = self.reply.as_mut() else {
            return Vec::new();
        };
        let pane = reply.pane;
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == pane) else {
            return Vec::new();
        };
        // Activity alone may change: a notification can follow the end of a
        // turn.
        if info.state_since != reply.since {
            reply.since = info.state_since;
            reply.activity = info.activity.clone();
            let flash = format!("{} has moved on, check again", info.name);
            self.set_flash(flash);
            return Vec::new();
        }
        let text = self.input.clone();
        let Some(paste) = self.paste_to_agent(pane, &text, "reply") else {
            return Vec::new();
        };
        self.reply_sent(pane);
        vec![paste]
    }

    /// Hands the typed prompt to the daemon's queue. The state may have moved
    /// on since the box opened: the daemon decides when to deliver.
    fn send_reply_queue(&mut self) -> Vec<Action> {
        if self.input.trim().is_empty() {
            return Vec::new();
        }
        let Some(pane) = self.reply.as_ref().map(|r| r.pane) else {
            return Vec::new();
        };
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == pane) else {
            return Vec::new();
        };
        if info.state.is_exited() {
            self.set_flash("can't queue: the agent has exited");
            return Vec::new();
        }
        let flash = format!("queued for {}", info.name);
        let text = std::mem::take(&mut self.input);
        self.close_reply();
        self.set_flash(flash);
        vec![Action::Send(ClientMsg::Queue { pane, text })]
    }

    /// Answers a permission prompt with one key, unless what was on screen when
    /// the reply opened may be gone.
    fn send_reply_key(&mut self, key: u8) -> Vec<Action> {
        let Some(reply) = self.reply.as_ref() else {
            return Vec::new();
        };
        let pane = reply.pane;
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == pane) else {
            return Vec::new();
        };
        if info.state != AgentState::Waiting
            || info.state_since != reply.since
            || info.activity != reply.activity
        {
            let flash = format!("{} has moved on, check again", info.name);
            self.close_reply();
            self.set_flash(flash);
            return Vec::new();
        }
        if self.overview_cols == 0 {
            self.set_flash("can't reply: the list doesn't show the prompt");
            return Vec::new();
        }
        self.reply_sent(pane);
        vec![Action::Send(ClientMsg::Input {
            pane,
            data: vec![key],
        })]
    }

    fn reply_sent(&mut self, pane: PaneId) {
        self.close_reply();
        if let Some(next) = self.next_to_answer(pane) {
            self.overview_select(next);
        }
    }

    /// The waiting agent after `sent`, in the order [`Self::focus_next_waiting`]
    /// visits them.
    fn next_to_answer(&self, sent: PaneId) -> Option<PaneId> {
        let waiting = |id: &PaneId| {
            self.panes
                .iter()
                .any(|p| p.info.id == *id && p.info.state == AgentState::Waiting)
        };
        let list: Vec<PaneId> = self.waiting_by_age().into_iter().filter(waiting).collect();
        let next = list
            .iter()
            .position(|&id| id == sent)
            .map_or(0, |i| (i + 1) % list.len());
        list.get(next).copied().filter(|&id| id != sent)
    }

    /// Moves the overview selection one row down (`dir` > 0) or up.
    fn overview_move_rows(&mut self, selected: usize, dir: isize) {
        let cols = self.overview_cols.max(1);
        let last = self.overview_order().len().saturating_sub(1);
        let selected = selected.min(last);
        let selected = if dir < 0 {
            selected.checked_sub(cols).unwrap_or(selected)
        } else if selected / cols < last / cols {
            // The last row may be shorter.
            (selected + cols).min(last)
        } else {
            selected
        };
        self.mode = Mode::Overview { selected };
    }

    /// Opens the theme picker on the theme in use.
    fn open_theme_pick(&mut self) {
        let selected = Theme::presets()
            .position(|(_, theme)| theme == self.saved_theme)
            .unwrap_or(0);
        self.mode = Mode::ThemePick { selected };
    }

    /// Moves the theme picker's selection by `delta` rows, stopping at the ends.
    fn theme_move(&mut self, selected: usize, delta: isize) {
        let last = Theme::presets().len().saturating_sub(1);
        self.mode = Mode::ThemePick {
            selected: selected.saturating_add_signed(delta).min(last),
        };
    }

    fn apply_theme(&mut self, index: usize) -> Vec<Action> {
        let Some((name, theme)) = Theme::presets().nth(index) else {
            return Vec::new();
        };
        self.saved_theme = theme;
        self.mode = Mode::Normal;
        vec![Action::SaveTheme(name)]
    }

    /// Says how saving the theme named by [`Action::SaveTheme`] went.
    pub(crate) fn theme_saved(&mut self, name: &str, result: Result<(), String>) {
        match result {
            Ok(()) => self.set_flash(format!("theme: {name}")),
            Err(e) => self.set_flash(format!("theme not saved: {e}")),
        }
    }

    /// Says if saving the width of [`Action::SaveSidebarWidth`] failed.
    pub(crate) fn sidebar_width_saved(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.set_flash(format!("sidebar width not saved: {e}"));
        }
    }

    /// Starts a drag of the edge, or on a second press resets the width.
    pub(crate) fn press_sidebar_edge(&mut self, max: u16, now: Instant) -> Vec<Action> {
        let last = self.sidebar_press.take();
        if last.is_some_and(|at| now.duration_since(at) < DOUBLE_CLICK) {
            let changed = self.sidebar_width != SIDEBAR_WIDTH;
            self.sidebar_width = SIDEBAR_WIDTH;
            self.wide_sidebar = true;
            let save = changed.then_some(Action::SaveSidebarWidth(SIDEBAR_WIDTH));
            return save.into_iter().collect();
        }
        self.sidebar_press = Some(now);
        let start = self.sidebar_width;
        self.sidebar_resize = Some(SidebarResize { max, start });
        Vec::new()
    }

    /// Follows the pointer: the edge goes under it, or snaps to the rail.
    fn drag_sidebar_edge(&mut self, resize: SidebarResize, column: u16) {
        let width = column.saturating_add(1);
        self.wide_sidebar = width >= SIDEBAR_SNAP;
        if self.wide_sidebar {
            self.sidebar_width = width.clamp(SIDEBAR_MIN, resize.max);
        }
    }

    /// Ends the drag and returns the width to save, if it changed. Ending on
    /// the rail keeps the width from before, for the sidebar to come back to.
    fn end_sidebar_resize(&mut self) -> Option<u16> {
        let resize = self.sidebar_resize.take()?;
        if !self.wide_sidebar {
            self.sidebar_width = resize.start;
        }
        (self.sidebar_width != resize.start).then_some(self.sidebar_width)
    }

    fn on_key_theme_pick(&mut self, key: KeyEvent, selected: usize) -> Vec<Action> {
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.theme_move(selected, 1),
            KeyCode::Up | KeyCode::Char('k') => self.theme_move(selected, -1),
            KeyCode::Enter => return self.apply_theme(selected),
            KeyCode::Esc | KeyCode::Char('q' | 't') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    /// Navigator rows: each workspace followed by its panes, in id order.
    pub fn navigator_rows(&self) -> Vec<NavRow> {
        let mut rows = Vec::new();
        for ws in &self.workspaces {
            rows.push(NavRow::Workspace(ws.id));
            rows.extend(
                self.panes
                    .iter()
                    .filter(|p| p.info.workspace == ws.id)
                    .map(|p| NavRow::Pane(p.info.id)),
            );
        }
        rows
    }

    /// Moves the navigator's selection by `delta` rows, stopping at the ends.
    fn navigator_move(&mut self, selected: NavRow, delta: isize) {
        let rows = self.navigator_rows();
        let at = rows.iter().position(|&r| r == selected).unwrap_or(0);
        let next = at
            .saturating_add_signed(delta)
            .min(rows.len().saturating_sub(1));
        if let Some(&selected) = rows.get(next) {
            self.mode = Mode::Navigator { selected };
        }
    }

    /// Closes the navigator and goes to `row`.
    fn navigator_pick(&mut self, row: NavRow) {
        self.mode = Mode::Normal;
        match row {
            NavRow::Workspace(id) => self.switch_workspace(id),
            NavRow::Pane(id) => self.show(id),
        }
    }

    fn on_key_navigator(&mut self, key: KeyEvent, selected: NavRow) -> Vec<Action> {
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.navigator_move(selected, 1),
            KeyCode::Up | KeyCode::Char('k') => self.navigator_move(selected, -1),
            KeyCode::Enter => self.navigator_pick(selected),
            KeyCode::Tab if self.has_workspace_cards() => {
                let ws = match selected {
                    NavRow::Workspace(id) => Some(id),
                    NavRow::Pane(id) => self.workspace_of(id),
                };
                self.mode = Mode::WorkspaceCards {
                    selected: ws.unwrap_or(self.current),
                };
            }
            KeyCode::Esc | KeyCode::Char('q' | 'g') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    /// Whether the workspace cards can be shown: they fit, and there are at
    /// least 2 workspaces to choose from.
    pub fn has_workspace_cards(&self) -> bool {
        self.workspace_cols > 0 && self.workspaces.len() >= 2
    }

    /// Records how many columns of workspace cards fit; with none, open cards
    /// give way to the navigator.
    pub fn set_workspace_cols(&mut self, cols: usize) {
        self.workspace_cols = cols;
        if cols == 0
            && let Mode::WorkspaceCards { selected } = self.mode
        {
            self.mode = Mode::Navigator {
                selected: NavRow::Workspace(selected),
            };
        }
    }

    fn on_key_workspace_cards(&mut self, key: KeyEvent, selected: WorkspaceId) -> Vec<Action> {
        let at = self
            .workspaces
            .iter()
            .position(|w| w.id == selected)
            .unwrap_or(0);
        let last = self.workspaces.len().saturating_sub(1);
        let cols = self.workspace_cols.max(1);
        let to = match key.code {
            KeyCode::Left | KeyCode::Char('h') => at.saturating_sub(1),
            KeyCode::Right | KeyCode::Char('l') => (at + 1).min(last),
            KeyCode::Up | KeyCode::Char('k') => at.checked_sub(cols).unwrap_or(at),
            // The last row may be shorter.
            KeyCode::Down | KeyCode::Char('j') if at / cols < last / cols => (at + cols).min(last),
            KeyCode::Enter => {
                self.open_workspace_card(selected);
                return Vec::new();
            }
            KeyCode::Char(d @ '1'..='9') => {
                let idx = usize::from(d as u8 - b'1');
                if let Some(id) = self.workspaces.get(idx).map(|w| w.id) {
                    self.open_workspace_card(id);
                }
                return Vec::new();
            }
            KeyCode::Tab => {
                self.mode = Mode::Navigator {
                    selected: NavRow::Workspace(selected),
                };
                return Vec::new();
            }
            KeyCode::Esc | KeyCode::Char('q' | 'g') => {
                self.mode = Mode::Normal;
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        if let Some(selected) = self.workspaces.get(to).map(|w| w.id) {
            self.mode = Mode::WorkspaceCards { selected };
        }
        Vec::new()
    }

    /// Closes the workspace cards and goes to workspace `id`.
    fn open_workspace_card(&mut self, id: WorkspaceId) {
        self.mode = Mode::Normal;
        self.switch_workspace(id);
    }

    /// What the palette lists for [`App::input`]: agents, the one needing
    /// attention first and the focused one last, then workspaces and commands.
    /// A query reorders them by how well they match.
    pub fn palette_lines(&self) -> Vec<PaletteLine> {
        let query = self.input.as_str();
        let workspace_name = |id: WorkspaceId| {
            let ws = self.workspaces.iter().find(|w| w.id == id);
            ws.map_or("", |w| w.name.as_str())
        };
        let mut order = self.overview_order();
        order.sort_by_key(|&id| Some(id) == self.focused);
        let agents = order
            .into_iter()
            .filter_map(|id| {
                let info = &self.panes.iter().find(|p| p.info.id == id)?.info;
                let fields = [
                    info.name.as_str(),
                    workspace_name(info.workspace),
                    info.branch.as_deref().unwrap_or_default(),
                ];
                Some((palette::score(query, &fields)?, PaletteRow::Pane(id)))
            })
            .collect();
        let workspaces = self
            .workspaces
            .iter()
            .filter_map(|w| {
                let score = palette::score(query, &[&w.name])?;
                Some((score, PaletteRow::Workspace(w.id)))
            })
            .collect();
        let review = self
            .focused_entry()
            .is_some_and(|e| e.info.branch.is_some());
        let queued = self
            .focused_entry()
            .is_some_and(|e| !e.info.queued.is_empty());
        let commands = Command::all(review)
            .filter(|&c| queued || c != Command::ClearQueue)
            .filter_map(|c| {
                let score = palette::score(query, &[c.title()])?;
                Some((score, PaletteRow::Command(c)))
            })
            .collect();
        palette::arrange(vec![
            ("Agents", agents),
            ("Workspaces", workspaces),
            ("Commands", commands),
        ])
    }

    /// The palette's lines without the headings.
    fn palette_rows(&self) -> Vec<PaletteRow> {
        self.palette_lines()
            .into_iter()
            .filter_map(|line| match line {
                PaletteLine::Row(row) => Some(row),
                PaletteLine::Heading(_) => None,
            })
            .collect()
    }

    fn open_palette(&mut self) {
        self.input.clear();
        self.palette_select_first();
    }

    fn close_palette(&mut self) {
        self.mode = Mode::Normal;
        self.input.clear();
    }

    fn palette_select_first(&mut self) {
        self.mode = Mode::Palette {
            selected: self.palette_rows().first().copied(),
        };
    }

    /// Moves the palette's selection by `delta` rows, stopping at the ends. A
    /// selection that is gone goes back to the first row.
    fn palette_move(&mut self, selected: Option<PaletteRow>, delta: isize) {
        let rows = self.palette_rows();
        let next = rows
            .iter()
            .position(|&r| Some(r) == selected)
            .map_or(0, |at| at.saturating_add_signed(delta))
            .min(rows.len().saturating_sub(1));
        self.mode = Mode::Palette {
            selected: rows.get(next).copied(),
        };
    }

    /// Closes the palette and goes to `row`, or runs it.
    fn palette_pick(&mut self, row: PaletteRow) -> Vec<Action> {
        self.mode = Mode::Normal;
        // Commands that prompt start from their own text, not the query.
        self.input.clear();
        match row {
            PaletteRow::Pane(id) => self.show(id),
            PaletteRow::Workspace(id) => self.switch_workspace(id),
            // Unlike the key, a row is easy to pick by mistake: ask first.
            PaletteRow::Command(Command::Close) => {
                if let Some(pane) = self.focused {
                    self.mode = Mode::Confirm(Pending::ClosePane(pane));
                }
            }
            PaletteRow::Command(command) => return self.run_command(command),
        }
        Vec::new()
    }

    fn on_key_palette(&mut self, key: KeyEvent, selected: Option<PaletteRow>) -> Vec<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Down => self.palette_move(selected, 1),
            KeyCode::Up => self.palette_move(selected, -1),
            KeyCode::Char('n') if ctrl => self.palette_move(selected, 1),
            KeyCode::Char('p') if ctrl => self.palette_move(selected, -1),
            KeyCode::Enter => {
                // Never act on a row the user didn't see selected.
                match selected.filter(|row| self.palette_rows().contains(row)) {
                    Some(row) => return self.palette_pick(row),
                    None => self.palette_select_first(),
                }
            }
            KeyCode::Esc => self.close_palette(),
            KeyCode::Backspace => {
                self.input.pop();
                self.palette_select_first();
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.input.push(c);
                self.palette_select_first();
            }
            _ => {}
        }
        Vec::new()
    }

    fn split_count(&self) -> usize {
        self.splits.as_ref().map_or(0, |t| t.leaves().len())
    }

    /// Focuses the split next to the focused one, if there is one.
    fn focus_side(&mut self, side: Side) {
        let next = self
            .focused
            .zip(self.splits.as_ref())
            .and_then(|(f, tree)| tree.neighbour(f, side));
        if let Some(id) = next {
            self.show(id);
        }
    }

    fn resize_focused(&mut self, side: Side) {
        if let (Some(f), Some(tree)) = (self.focused, self.splits.as_mut()) {
            tree.resize(f, side, RESIZE_STEP);
        }
    }

    /// Removes the focused split; its agent keeps running.
    fn unsplit(&mut self) {
        if self.split_count() < 2 {
            self.set_flash("no split to remove");
            return;
        }
        let (Some(f), Some(tree)) = (self.focused, self.splits.take()) else {
            return;
        };
        let (rest, sibling) = tree.remove(f);
        self.splits = rest;
        match sibling {
            Some(id) => self.show(id),
            None => self.focused = None,
        }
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
        self.show(ids[next]);
    }

    /// Panes that need attention: permission prompts, then other waiting agents,
    /// then pull requests in trouble; longest in its state first (ties by id).
    fn waiting_by_age(&self) -> Vec<PaneId> {
        let mut v: Vec<_> = self
            .panes
            .iter()
            .filter(|p| p.info.needs_attention())
            .map(|p| {
                let permission = p
                    .info
                    .activity
                    .as_ref()
                    .is_some_and(|a| a.kind == octo_protocol::ActivityKind::Permission);
                let class = match p.info.state {
                    AgentState::Waiting if permission => 0,
                    AgentState::Waiting => 1,
                    _ => 2,
                };
                (class, p.info.state_since, p.info.id)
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
        self.show(list[next]);
    }

    pub fn on_paste(&mut self, text: String) -> Vec<Action> {
        if self.offline.is_some() {
            return Vec::new();
        }
        self.selection = None;
        if let Some(form) = self.spawn.as_mut() {
            form.paste(&text);
            return Vec::new();
        }
        if self.mode == Mode::Issues
            && let Some(picker) = self.issues.as_mut()
        {
            text.chars()
                .filter(|c| !c.is_control())
                .for_each(|c| picker.type_char(c));
            return Vec::new();
        }
        let replying = self.reply.as_ref().map(|r| r.kind);
        let palette = matches!(self.mode, Mode::Palette { .. });
        let typing = matches!(replying, Some(ReplyKind::Text | ReplyKind::Queue));
        if palette || matches!(self.mode, Mode::Prompt(_)) || typing {
            // The box is one line, and pasting must not submit it.
            let text = text.replace("\r\n", "\n").replace(['\r', '\n'], " ");
            self.input.extend(text.chars().filter(|c| !c.is_control()));
            if palette {
                self.palette_select_first();
            }
            return Vec::new();
        }
        if let Some(search) = self.search.as_mut().filter(|s| s.typing) {
            // As above: one line, and it doesn't end the typing.
            let text = text.replace("\r\n", "\n").replace(['\r', '\n'], " ");
            search.text.extend(text.chars().filter(|c| !c.is_control()));
            self.search_again();
            return Vec::new();
        }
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

    /// Keys are dropped, not queued: replaying old ones into an agent is
    /// dangerous.
    fn on_key_offline(&mut self, key: KeyEvent) -> Vec<Action> {
        let after_prefix = std::mem::replace(&mut self.offline_prefix, self.prefix.matches(&key));
        if after_prefix && key.code == KeyCode::Char('d') {
            return vec![Action::Detach];
        }
        Vec::new()
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Action> {
        if self.offline.is_some() {
            return self.on_key_offline(key);
        }
        // Any key cancels a selection; Esc does only that.
        if self.selection.take().is_some() && key.code == KeyCode::Esc {
            return Vec::new();
        }
        match self.mode {
            Mode::Normal => self.on_key_normal(key),
            Mode::Prefix => {
                self.mode = Mode::Normal;
                self.on_key_prefix(key)
            }
            Mode::Spawn => self.on_key_spawn(key),
            Mode::Issues => self.on_key_issues(key),
            Mode::SplitPick { dir, selected } => self.on_key_split_pick(key, dir, selected),
            Mode::Scroll => self.on_key_scroll(key),
            Mode::Diff => self.on_key_diff(key),
            Mode::Confirm(pending) => self.on_key_confirm(key, pending),
            Mode::Overview { .. } if self.reply.is_some() => self.on_key_reply(key),
            Mode::Overview { selected } => self.on_key_overview(key, selected),
            Mode::Board { selected } => self.on_key_board(key, selected),
            Mode::Files { selected } => self.on_key_files(key, selected),
            Mode::Away { selected } => self.on_key_away(key, selected),
            Mode::Navigator { selected } => self.on_key_navigator(key, selected),
            Mode::WorkspaceCards { selected } => self.on_key_workspace_cards(key, selected),
            Mode::Prompt(what) => self.on_key_prompt(key, what),
            Mode::Menu { on, selected } => self.on_key_menu(key, on, selected),
            Mode::ThemePick { selected } => self.on_key_theme_pick(key, selected),
            Mode::PrPreview => self.on_key_pr_preview(key),
            Mode::CatchUp => self.on_key_catch_up(key),
            Mode::PhoneView => self.on_key_phone_view(key),
            Mode::PhoneDevices { selected } => self.on_key_phone_devices(key, selected),
            Mode::Help { scroll } => self.on_key_help(key, scroll),
            Mode::Palette { selected } => self.on_key_palette(key, selected),
        }
    }

    fn on_key_menu(&mut self, key: KeyEvent, on: MenuFor, selected: usize) -> Vec<Action> {
        let last = self.menu_items(on).len() - 1;
        let pick = match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.mode = Mode::Menu {
                    on,
                    selected: selected.saturating_sub(1),
                };
                return Vec::new();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.mode = Mode::Menu {
                    on,
                    selected: (selected + 1).min(last),
                };
                return Vec::new();
            }
            KeyCode::Enter => selected,
            KeyCode::Char('r') => 0,
            KeyCode::Char('p') if matches!(on, MenuFor::Pane { .. }) => 1,
            // Close is the last entry of both menus.
            KeyCode::Char('c') => last,
            KeyCode::Esc | KeyCode::Char('q') => {
                self.mode = Mode::Normal;
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        self.menu_pick(on, pick)
    }

    /// Opens the menu for `on`, leaving scroll mode or the diff view first.
    fn open_menu(&mut self, on: MenuFor) -> Vec<Action> {
        let actions = if self.mode == Mode::Scroll {
            self.leave_scroll()
        } else {
            Vec::new()
        };
        if self.reviewed_pane().is_some() {
            self.leave_review();
        }
        self.mode = Mode::Menu { on, selected: 0 };
        actions
    }

    /// The entries of [`Mode::Menu`] for `on`, in order.
    pub fn menu_items(&self, on: MenuFor) -> &'static [&'static str] {
        match on {
            MenuFor::Workspace(_) => &["Rename", "Close"],
            MenuFor::Pane { pane, .. } if self.is_pinned(pane) => &["Rename", "Unpin", "Close"],
            MenuFor::Pane { .. } => &["Rename", "Pin", "Close"],
        }
    }

    fn is_pinned(&self, pane: PaneId) -> bool {
        self.panes
            .iter()
            .any(|p| p.info.id == pane && p.info.pinned)
    }

    /// Asks the daemon to pin `pane`, or to unpin it if it is pinned.
    fn toggle_pin(&self, pane: PaneId) -> Vec<Action> {
        let pinned = !self.is_pinned(pane);
        vec![Action::Send(ClientMsg::PinPane { pane, pinned })]
    }

    /// Runs entry `i` of [`App::menu_items`] for `on`.
    fn menu_pick(&mut self, on: MenuFor, i: usize) -> Vec<Action> {
        self.mode = Mode::Normal;
        match (i, on) {
            (0, MenuFor::Pane { pane, .. }) => self.prompt_rename_pane(pane),
            (1, MenuFor::Pane { pane, .. }) => return self.toggle_pin(pane),
            (2, MenuFor::Pane { pane, .. }) => self.mode = Mode::Confirm(Pending::ClosePane(pane)),
            (0, MenuFor::Workspace(workspace)) => {
                // Start from the current name, so a small fix is a small edit.
                self.input = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == workspace)
                    .map(|w| w.name.clone())
                    .unwrap_or_default();
                self.mode = Mode::Prompt(PromptFor::Rename(workspace));
            }
            (1, MenuFor::Workspace(workspace)) => {
                if self.workspaces.len() < 2 {
                    self.set_flash("can't close the last workspace");
                } else {
                    self.mode = Mode::Confirm(Pending::CloseWorkspace(workspace));
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Asks for a new name for `pane`, starting from the current one.
    fn prompt_rename_pane(&mut self, pane: PaneId) {
        if let Some(entry) = self.panes.iter().find(|p| p.info.id == pane) {
            self.input = entry.info.name.clone();
            self.mode = Mode::Prompt(PromptFor::RenamePane(pane));
        }
    }

    /// Pushes `pane`'s worktree. A title opens a new pull request.
    fn open_pr(&mut self, pane: PaneId, title: Option<String>) -> Action {
        self.set_flash("pushing…");
        Action::Send(ClientMsg::OpenPr { pane, title })
    }

    /// Edits [`App::input`]; Enter applies it, Esc drops it.
    fn on_key_prompt(&mut self, key: KeyEvent, what: PromptFor) -> Vec<Action> {
        match key.code {
            KeyCode::Esc => self.mode = prompt_closed(what),
            KeyCode::Enter => {
                self.mode = prompt_closed(what);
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
                    PromptFor::Comment => self.save_comment(text),
                    PromptFor::PullRequest(pane) if !text.is_empty() => {
                        return vec![self.open_pr(pane, Some(text.to_owned()))];
                    }
                    PromptFor::PullRequest(_) => {}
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

    /// The comment `c` edits and `x` deletes: the last one ending on the
    /// cursor's row. An outdated one can only be deleted.
    fn comment_at_cursor(&self, outdated_too: bool) -> Option<usize> {
        let diff = self.diff.as_ref()?;
        self.drafts.get(&diff.pane)?.iter().rposition(|c| {
            diff.representative(c.rows.1) == diff.cursor && (outdated_too || !c.outdated)
        })
    }

    /// The comment a new text would replace; a range always adds one.
    fn edited_comment(&self) -> Option<usize> {
        self.diff.as_ref().filter(|d| d.anchor.is_none())?;
        self.comment_at_cursor(false)
    }

    /// Whether the cursor's row belongs to a file; says so otherwise.
    fn cursor_in_file(&mut self) -> bool {
        let in_file = self
            .diff
            .as_ref()
            .and_then(|d| d.parsed.rows.get(d.cursor))
            .is_some_and(|r| r.file.is_some());
        if !in_file {
            self.set_flash("there is no file here to comment on");
        }
        in_file
    }

    /// Marks the cursor's file as viewed and moves on to the next one that
    /// isn't, or takes the mark back.
    fn toggle_viewed(&mut self) {
        let page = usize::from(self.focused_size().rows.max(1));
        let Some(diff) = self.diff.as_mut() else {
            return;
        };
        diff.anchor = None;
        let index = diff.parsed.rows.get(diff.cursor).and_then(|r| r.file);
        let Some((index, file)) = index.and_then(|i| Some((i, diff.parsed.files.get(i)?))) else {
            self.set_flash("there is no file here");
            return;
        };
        let marks = self.viewed.entry(diff.pane).or_default();
        let was_viewed = diff.viewed.get(index) == Some(&true);
        if was_viewed {
            marks.remove(&file.path);
        } else {
            marks.insert(file.path.clone(), file.fingerprint);
        }
        let viewed = marked(marks, &diff.parsed);
        let next = (index + 1..viewed.len())
            .find(|&i| !was_viewed && viewed.get(i) == Some(&false))
            .and_then(|i| diff.parsed.files.get(i))
            .map(|f| f.first_row);
        diff.set_viewed(viewed, page);
        if let Some(row) = next {
            diff.move_to(row, page);
        }
    }

    /// Puts the cursor on the header of file `index` of the diff.
    fn jump_to_file(&mut self, index: usize) {
        let page = usize::from(self.focused_size().rows.max(1));
        let Some(diff) = self.diff.as_mut() else {
            return;
        };
        if let Some(row) = diff.parsed.files.get(index).map(|f| f.first_row) {
            diff.anchor = None;
            diff.move_to(row, page);
        }
    }

    fn prompt_comment(&mut self) {
        let text = self.edited_comment().and_then(|i| {
            let pane = self.diff.as_ref()?.pane;
            Some(self.drafts.get(&pane)?.get(i)?.text.clone())
        });
        if text.is_none() && !self.cursor_in_file() {
            return;
        }
        self.input = text.unwrap_or_default();
        self.mode = Mode::Prompt(PromptFor::Comment);
    }

    fn save_comment(&mut self, text: &str) {
        let edited = self.edited_comment();
        let Some(diff) = self.diff.as_mut() else {
            return;
        };
        let rows = diff.selected_rows();
        diff.anchor = None;
        if text.is_empty() {
            return;
        }
        let drafts = self.drafts.entry(diff.pane).or_default();
        if let Some(old) = edited.and_then(|i| drafts.get_mut(i)) {
            old.text = text.to_owned();
        } else if let Some(new) = review::comment(&diff.parsed, &diff.lines, rows, text.to_owned())
        {
            drafts.push(new);
        }
    }

    fn delete_comment(&mut self) {
        let Some(at) = self.comment_at_cursor(true) else {
            self.cursor_in_file();
            return;
        };
        if let Some(diff) = &self.diff
            && let Some(drafts) = self.drafts.get_mut(&diff.pane)
        {
            drafts.remove(at);
        }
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

    /// Tells the daemon which finished turns the user has seen, after input
    /// that may have moved the focus from `before`: that of the pane they went
    /// to, and of the one they were looking at.
    pub fn seen_since(&self, before: Option<PaneId>) -> Vec<Action> {
        if self.focused == before {
            return Vec::new();
        }
        [before, self.focused]
            .into_iter()
            .flatten()
            .filter(|&id| {
                self.panes.iter().any(|p| {
                    p.info.id == id
                        && p.info.state == AgentState::Waiting
                        && p.info
                            .activity
                            .as_ref()
                            .is_some_and(|a| a.kind == ActivityKind::TurnDone)
                })
            })
            .map(|pane| Action::Send(ClientMsg::Seen { pane }))
            .collect()
    }

    /// Handles a mouse event already resolved to a [`Target`] by `view::hit`.
    /// Left presses focus tiles, toggle zoom and pick overview rows; right
    /// presses open the menu of a workspace or agent, whose selection follows the pointer.
    pub fn on_mouse(&mut self, ev: MouseEvent, target: Option<Target>) -> Vec<Action> {
        if self.offline.is_some() {
            return Vec::new();
        }
        // A drag in progress is ours: the program under the pointer must not
        // see it.
        if let Some(actions) = self.on_selecting(&ev) {
            return actions;
        }
        if let Some(resize) = self.sidebar_resize {
            match ev.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    self.sidebar_press = None;
                    self.drag_sidebar_edge(resize, ev.column);
                    return Vec::new();
                }
                MouseEventKind::Up(_) => {
                    let width = self.end_sidebar_resize();
                    return width.map(Action::SaveSidebarWidth).into_iter().collect();
                }
                // The release was lost; this press starts over.
                MouseEventKind::Down(_) => {
                    self.end_sidebar_resize();
                }
                _ => return Vec::new(),
            }
        }
        // The card being replied to must stay the selected one.
        if self.reply.is_some() {
            return Vec::new();
        }
        if self.mode == Mode::PrPreview {
            let lines = WHEEL_LINES;
            match ev.kind {
                MouseEventKind::ScrollUp => self.scroll_pr_preview(-lines),
                MouseEventKind::ScrollDown => self.scroll_pr_preview(lines),
                _ => {}
            }
            return Vec::new();
        }
        if self.mode == Mode::CatchUp {
            let lines = WHEEL_LINES;
            match ev.kind {
                MouseEventKind::ScrollUp => self.scroll_catch_up(-lines),
                MouseEventKind::ScrollDown => self.scroll_catch_up(lines),
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Files { selected } = self.mode {
            match ev.kind {
                MouseEventKind::ScrollUp => self.files_move(selected, -1),
                MouseEventKind::ScrollDown => self.files_move(selected, 1),
                MouseEventKind::Down(_) if target == Some(Target::FilesOutside) => {
                    self.mode = Mode::Normal;
                }
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Board { selected } = self.mode {
            let selected = self.board_selected(selected);
            match ev.kind {
                MouseEventKind::ScrollUp => self.board_move(selected, 0, -1),
                MouseEventKind::ScrollDown => self.board_move(selected, 0, 1),
                MouseEventKind::Down(MouseButton::Left) => {
                    if let Some(Target::BoardCard(id)) = target {
                        self.show(id);
                        self.mode = Mode::Normal;
                    }
                }
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Away { selected } = self.mode {
            match ev.kind {
                MouseEventKind::ScrollUp => self.away_move(selected, -1),
                MouseEventKind::ScrollDown => self.away_move(selected, 1),
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::WorkspaceCards { selected } = self.mode {
            // The wheel moves a row, like the arrows.
            let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
            match ev.kind {
                MouseEventKind::ScrollUp => {
                    return self.on_key_workspace_cards(key(KeyCode::Up), selected);
                }
                MouseEventKind::ScrollDown => {
                    return self.on_key_workspace_cards(key(KeyCode::Down), selected);
                }
                MouseEventKind::Down(MouseButton::Left) => match target {
                    Some(Target::WorkspaceCard(id)) => self.open_workspace_card(id),
                    _ => self.mode = Mode::Normal,
                },
                _ => {}
            }
            return self.take_actions();
        }
        if let Mode::Help { scroll } = self.mode {
            match ev.kind {
                MouseEventKind::ScrollUp => self.scroll_help(scroll, -WHEEL_LINES),
                MouseEventKind::ScrollDown => self.scroll_help(scroll, WHEEL_LINES),
                MouseEventKind::Down(_) if target == Some(Target::HelpOutside) => {
                    self.mode = Mode::Normal;
                }
                _ => {}
            }
            return Vec::new();
        }
        if let Some((index, area)) = self.drag {
            match ev.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    let width = u32::from(area.width.max(1));
                    let x = u32::from(ev.column.saturating_sub(area.x)).min(width);
                    let ratio = u16::try_from(x * 100 / width).unwrap_or(100);
                    if let Some(tree) = self.splits.as_mut() {
                        tree.set_ratio(index, ratio);
                    }
                }
                MouseEventKind::Up(_) => self.drag = None,
                _ => {}
            }
            return Vec::new();
        }
        if let Some(drag) = self.sidebar_drag {
            match ev.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    let over = match target {
                        Some(Target::Sidebar(id))
                            if id != drag.pane && self.same_pin(drag.pane, id) =>
                        {
                            Some(id)
                        }
                        _ => None,
                    };
                    self.sidebar_drag = Some(SidebarDrag { over, ..drag });
                    return Vec::new();
                }
                MouseEventKind::Up(_) => {
                    self.sidebar_drag = None;
                    return match drag.over {
                        Some(to)
                            if self.can_sidebar_drag(drag.pane)
                                && self.can_sidebar_drag(to)
                                && self.same_pin(drag.pane, to) =>
                        {
                            vec![Action::Send(ClientMsg::MovePane {
                                pane: drag.pane,
                                to,
                            })]
                        }
                        _ => Vec::new(),
                    };
                }
                // The release was lost; this press starts over.
                MouseEventKind::Down(_) => self.sidebar_drag = None,
                _ => {}
            }
        }
        if let Some(drag) = self.workspace_drag {
            match ev.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    let (over, left) = match target {
                        Some(Target::Workspace(id)) if id == drag.workspace => (None, false),
                        Some(Target::Workspace(id)) => (Some(id), true),
                        _ => (None, true),
                    };
                    self.workspace_drag = Some(WorkspaceDrag {
                        over,
                        menu: drag.menu && !left,
                        ..drag
                    });
                    return Vec::new();
                }
                MouseEventKind::Up(_) => {
                    self.workspace_drag = None;
                    return self.drop_workspace(drag, target);
                }
                // The release was lost; this press starts over.
                MouseEventKind::Down(_) => self.workspace_drag = None,
                _ => {}
            }
        }
        if ev.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(Target::Divider { index, area }) = target
            && matches!(self.mode, Mode::Normal | Mode::Scroll | Mode::Diff)
        {
            self.drag = Some((index, area));
            return Vec::new();
        }
        if ev.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(Target::SidebarEdge { max }) = target
            && matches!(self.mode, Mode::Normal | Mode::Scroll | Mode::Diff)
        {
            return self.press_sidebar_edge(max, Instant::now());
        }
        if ev.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(Target::Toast(i)) = target
        {
            // The pane may have been closed since the toast appeared.
            if let Some(id) = self.toasts.remove(i).and_then(|t| t.pane)
                && self.workspace_of(id).is_some()
            {
                self.show(id);
            }
            return self.take_actions();
        }
        if let Some(actions) = self.on_wheel_or_passthrough(&ev, target) {
            return actions;
        }
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {}
            MouseEventKind::Down(MouseButton::Right) => return self.on_right_press(&ev, target),
            MouseEventKind::Moved | MouseEventKind::Drag(_) => {
                if let Mode::Menu { selected, .. } = &mut self.mode
                    && let Some(Target::MenuItem(i)) = target
                {
                    *selected = i;
                }
                return Vec::new();
            }
            _ => return Vec::new(),
        }
        if self.mode == Mode::Diff
            && let Some(Target::DiffFile(index)) = target
        {
            self.jump_to_file(index);
            return Vec::new();
        }
        if matches!(self.mode, Mode::Overview { .. }) {
            match target {
                Some(Target::OverviewRow(i)) => {
                    if let Some(&id) = self.overview_order().get(i) {
                        self.show(id);
                    }
                    self.mode = Mode::Normal;
                }
                Some(Target::OverviewOutside) => self.mode = Mode::Normal,
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Navigator { .. } = self.mode {
            match target {
                Some(Target::NavigatorRow(row)) => self.navigator_pick(row),
                Some(Target::NavigatorOutside) => self.mode = Mode::Normal,
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Menu { on, .. } = self.mode {
            match target {
                Some(Target::MenuItem(i)) => return self.menu_pick(on, i),
                Some(Target::MenuOutside) => self.mode = Mode::Normal,
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::ThemePick { .. } = self.mode {
            match target {
                Some(Target::ThemeRow(i)) => return self.apply_theme(i),
                Some(Target::ThemeOutside) => self.mode = Mode::Normal,
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Palette { .. } = self.mode {
            match target {
                Some(Target::PaletteRow(row)) => return self.palette_pick(row),
                Some(Target::PaletteOutside) => self.close_palette(),
                _ => {}
            }
            return Vec::new();
        }
        if !matches!(self.mode, Mode::Normal | Mode::Scroll | Mode::Diff) {
            return Vec::new();
        }
        // The current workspace's menu waits for the release: see
        // `drop_workspace`.
        if let Some(Target::Workspace(id)) = target {
            self.workspace_drag = Some(WorkspaceDrag {
                workspace: id,
                over: None,
                menu: id == self.current,
            });
        }
        let actions = match target {
            Some(Target::Workspace(id)) if id != self.current => {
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
                self.show(id);
                actions
            }
            _ => Vec::new(),
        };
        self.start_selection(&ev, target);
        if let Some(Target::Sidebar(pane)) = target
            && self.can_sidebar_drag(pane)
        {
            self.sidebar_drag = Some(SidebarDrag { pane, over: None });
        }
        actions
    }

    /// Ends a drag in the workspace bar, released over `target`.
    fn drop_workspace(&mut self, drag: WorkspaceDrag, target: Option<Target>) -> Vec<Action> {
        let listed = |id| self.workspaces.iter().any(|w| w.id == id);
        if let Some(to) = drag.over {
            return if listed(drag.workspace) && listed(to) {
                vec![Action::Send(ClientMsg::MoveWorkspace {
                    workspace: drag.workspace,
                    to,
                })]
            } else {
                Vec::new()
            };
        }
        if drag.menu
            && target == Some(Target::Workspace(drag.workspace))
            && matches!(self.mode, Mode::Normal | Mode::Scroll | Mode::Diff)
        {
            return self.open_menu(MenuFor::Workspace(drag.workspace));
        }
        Vec::new()
    }

    /// Whether `pane` can take part in a sidebar drag: an agent of the current
    /// workspace, in a sidebar ordered by hand.
    fn can_sidebar_drag(&self, pane: PaneId) -> bool {
        self.sidebar_order == SidebarOrder::Created && self.workspace_of(pane) == Some(self.current)
    }

    /// Whether both panes are pinned or both are not: a move across that line
    /// would not show.
    fn same_pin(&self, a: PaneId, b: PaneId) -> bool {
        let pinned = |id| {
            self.panes
                .iter()
                .find(|p| p.info.id == id)
                .map(|p| p.info.pinned)
        };
        pinned(a) == pinned(b)
    }

    /// Starts selecting at a left press in the focused pane's terminal area,
    /// unless its program gets the drags.
    fn start_selection(&mut self, ev: &MouseEvent, target: Option<Target>) {
        let Some(Target::Term { pane, col, row }) = target else {
            return;
        };
        if !matches!(self.mode, Mode::Normal | Mode::Scroll) || self.focused != Some(pane) {
            return;
        }
        let Some(entry) = self.focused_entry() else {
            return;
        };
        let screen = entry.mirror.screen();
        if self.mode == Mode::Normal
            && screen.mouse_protocol_mode() != vt100::MouseProtocolMode::None
        {
            return;
        }
        let origin = (ev.column.saturating_sub(col), ev.row.saturating_sub(row));
        self.selection = Some(Selection::new(
            pane,
            screen.clone(),
            origin,
            ev.column,
            ev.row,
        ));
    }

    /// Drags, wheel turns and the release belong to the selection in progress.
    /// `None` means the caller should go on.
    fn on_selecting(&mut self, ev: &MouseEvent) -> Option<Vec<Action>> {
        let sel = self.selection.as_mut()?;
        match ev.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                sel.drag_to(ev.column, ev.row);
                sel.autoscroll();
            }
            MouseEventKind::ScrollUp => sel.scroll_by(WHEEL_LINES),
            MouseEventKind::ScrollDown => sel.scroll_by(-WHEEL_LINES),
            MouseEventKind::Up(MouseButton::Left) => {
                let text = self.selection.take().and_then(|s| s.text());
                return Some(text.map_or_else(Vec::new, |text| {
                    let lines = text.lines().count();
                    let s = if lines == 1 { "" } else { "s" };
                    self.set_flash(format!("copied {lines} line{s}"));
                    vec![Action::Copy(text)]
                }));
            }
            // Another press means the release got lost.
            MouseEventKind::Down(_) => {
                self.selection = None;
                return None;
            }
            _ => {}
        }
        Some(Vec::new())
    }

    /// Opens the menu of the workspace or agent under the pointer, without
    /// switching to it; with the menu open, a press outside closes it.
    fn on_right_press(&mut self, ev: &MouseEvent, target: Option<Target>) -> Vec<Action> {
        match (self.mode, target) {
            (Mode::Normal | Mode::Scroll | Mode::Diff, Some(Target::Workspace(id))) => {
                return self.open_menu(MenuFor::Workspace(id));
            }
            (
                Mode::Normal | Mode::Scroll | Mode::Diff,
                Some(Target::Sidebar(pane) | Target::Header(pane)),
            ) => {
                return self.open_menu(MenuFor::Pane {
                    pane,
                    col: ev.column,
                    row: ev.row,
                });
            }
            (Mode::Menu { .. }, Some(Target::MenuOutside)) => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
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
        // Issue picker: the wheel moves the highlight, nothing else gets through.
        if self.mode == Mode::Issues {
            if let Some(picker) = self.issues.as_mut().filter(|_| dir != 0) {
                picker.move_by(if dir > 0 { -1 } else { 1 });
            }
            return Some(Vec::new());
        }
        // Overview: the wheel moves the selection.
        if let Mode::Overview { selected } = self.mode {
            if dir != 0 {
                self.overview_move_rows(selected, -dir);
            }
            return (dir != 0).then(Vec::new);
        }
        // Navigator: likewise.
        if let Mode::Navigator { selected } = self.mode {
            if dir != 0 {
                self.navigator_move(selected, -dir);
            }
            return (dir != 0).then(Vec::new);
        }
        // Theme picker: likewise.
        if let Mode::ThemePick { selected } = self.mode {
            if dir != 0 {
                self.theme_move(selected, -dir);
            }
            return (dir != 0).then(Vec::new);
        }
        // Palette: likewise.
        if let Mode::Palette { selected } = self.mode {
            if dir != 0 {
                self.palette_move(selected, -dir);
            }
            return (dir != 0).then(Vec::new);
        }
        // Diff view: the wheel scrolls the diff.
        if self.mode == Mode::Diff {
            if dir != 0 {
                let page = usize::from(self.focused_size().rows.max(1));
                if let Some(diff) = self.diff.as_mut() {
                    let step = WHEEL_LINES.unsigned_abs();
                    let offset = if dir > 0 {
                        diff.offset.saturating_sub(step)
                    } else {
                        diff.offset + step
                    };
                    diff.scroll_to(offset, page);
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
                    vec![Action::Send(mouse_input(ev.kind, pane, data))]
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
            self.show(pane);
        }
        if self.mode == Mode::Normal
            && let Some(Target::Term { col, row, .. }) = target
            && let Some(data) = self.wheel_input(ev, dir, col, row)
        {
            actions.push(Action::Send(mouse_input(ev.kind, pane, data)));
            return Some(actions);
        }
        if dir > 0 {
            let history = self.focused_mirror_mut().map_or(0, |m| m.scrollback_len());
            if history == 0 {
                return Some(actions);
            }
            if self.mode != Mode::Scroll {
                self.mode = Mode::Scroll;
                if !self.mouse {
                    actions.push(Action::SetMouseCapture(true));
                }
            }
            self.forget_match();
            if let Some(mirror) = self.focused_mirror_mut() {
                mirror.scroll_by(WHEEL_LINES);
            }
        } else if self.mode == Mode::Scroll {
            self.forget_match();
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

    /// What a wheel turn types into the focused pane's program, if it takes
    /// the wheel itself: a mouse event if it asked for the mouse, else arrow
    /// keys if it is full screen and so has no history to scroll.
    fn wheel_input(&self, ev: &MouseEvent, dir: isize, col: u16, row: u16) -> Option<Vec<u8>> {
        let screen = self.focused_entry()?.mirror.screen();
        let mode = screen.mouse_protocol_mode();
        if mode != vt100::MouseProtocolMode::None {
            return keys::encode_mouse(ev, col, row, mode, screen.mouse_protocol_encoding());
        }
        if !screen.alternate_screen() {
            return None;
        }
        let code = if dir > 0 { KeyCode::Up } else { KeyCode::Down };
        let arrow = KeyEvent::new(code, KeyModifiers::NONE);
        let bytes = keys::encode(arrow, screen.application_cursor())?;
        Some(bytes.repeat(WHEEL_LINES.unsigned_abs()))
    }

    /// Scrolls the focused pane by `lines` (positive is older). Does nothing
    /// outside scroll mode.
    pub fn on_scroll(&mut self, lines: isize) -> Vec<Action> {
        if self.mode == Mode::Scroll {
            self.forget_match();
            if let Some(mirror) = self.focused_mirror_mut() {
                mirror.scroll_by(lines);
            }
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
        self.search = None;
        if let Some(mirror) = self.focused_mirror_mut() {
            mirror.scroll_to(0);
        }
        if self.mouse {
            Vec::new()
        } else {
            vec![Action::SetMouseCapture(false)]
        }
    }

    /// A key while the search text is being typed.
    fn on_key_search(&mut self, key: KeyEvent) {
        let Some(search) = self.search.as_mut() else {
            return;
        };
        match key.code {
            KeyCode::Enter if search.text.is_empty() => self.search = None,
            KeyCode::Enter => search.typing = false,
            KeyCode::Esc => {
                let origin = search.origin;
                self.search = None;
                if let Some(mirror) = self.focused_mirror_mut() {
                    mirror.scroll_to(origin);
                }
            }
            KeyCode::Backspace => {
                if search.text.pop().is_some() {
                    self.search_again();
                }
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                search.text.push(c);
                self.search_again();
            }
            _ => {}
        }
    }

    /// Jumps to the nearest match at or above the bottom of the view the search
    /// started from, wrapping around. Without one, goes back to that view.
    fn search_again(&mut self) {
        let Some(mut search) = self.search.take() else {
            return;
        };
        search.query = Query::new(&search.text);
        search.current = None;
        search.count = None;
        if let Some(mirror) = self.focused_mirror_mut() {
            mirror.scroll_to(search.origin);
            if let Some(query) = &search.query {
                let hits = mirror.find(query);
                let history = mirror.scrollback_len();
                let rows = mirror.screen().size().0.get();
                let bottom = history - mirror.scroll_offset() + usize::from(rows) - 1;
                let found = hits
                    .iter()
                    .rposition(|hit| hit.line <= bottom)
                    .or_else(|| hits.len().checked_sub(1));
                show_match(mirror, &mut search, &hits, found);
            }
        }
        self.search = Some(search);
    }

    /// Moves to the next older match, or the next newer one, wrapping around.
    /// Without a current match it goes on from the view.
    fn search_next(&mut self, older: bool) {
        let Some(mut search) = self.search.take() else {
            return;
        };
        if let Some(mirror) = self.focused_mirror_mut()
            && let Some(query) = &search.query
        {
            let hits = mirror.find(query);
            let top = mirror.scrollback_len() - mirror.scroll_offset();
            let bottom = top + usize::from(mirror.screen().size().0.get()) - 1;
            let current = search
                .current
                .map(|(row, col)| (top + usize::from(row), col));
            let found = if older {
                hits.iter()
                    .rposition(|hit| match current {
                        Some(current) => (hit.line, hit.col) < current,
                        None => hit.line <= bottom,
                    })
                    .or_else(|| hits.len().checked_sub(1))
            } else {
                hits.iter()
                    .position(|hit| match current {
                        Some(current) => (hit.line, hit.col) > current,
                        None => hit.line >= top,
                    })
                    .or_else(|| (!hits.is_empty()).then_some(0))
            };
            show_match(mirror, &mut search, &hits, found);
        }
        self.search = Some(search);
    }

    /// The view moved under the current match; the query stays.
    fn forget_match(&mut self) {
        if let Some(search) = self.search.as_mut() {
            search.current = None;
            search.count = None;
        }
    }

    fn on_key_scroll(&mut self, key: KeyEvent) -> Vec<Action> {
        if self.search.as_ref().is_some_and(|s| s.typing) {
            self.on_key_search(key);
            return Vec::new();
        }
        let page = self
            .focused_entry()
            .map_or(1, |e| e.mirror.screen().size().0.get() as isize);
        match key.code {
            KeyCode::PageUp => return self.on_scroll(page),
            KeyCode::PageDown => return self.on_scroll(-page),
            KeyCode::Up | KeyCode::Char('k') => return self.on_scroll(1),
            KeyCode::Down | KeyCode::Char('j') => return self.on_scroll(-1),
            KeyCode::Char('g') => {
                self.forget_match();
                if let Some(mirror) = self.focused_mirror_mut() {
                    mirror.scroll_to(mirror.scrollback_len());
                }
            }
            KeyCode::Char('G') => {
                self.forget_match();
                if let Some(mirror) = self.focused_mirror_mut() {
                    mirror.scroll_to(0);
                }
            }
            KeyCode::Char('/') => {
                let origin = self.focused_mirror_mut().map_or(0, |m| m.scroll_offset());
                self.search = Some(Search {
                    typing: true,
                    origin,
                    ..Search::default()
                });
            }
            KeyCode::Char('n') => self.search_next(true),
            KeyCode::Char('N') => self.search_next(false),
            KeyCode::Esc if self.search.is_some() => self.search = None,
            KeyCode::Esc | KeyCode::Char('q') => return self.leave_scroll(),
            _ => {}
        }
        Vec::new()
    }

    fn on_key_diff(&mut self, key: KeyEvent) -> Vec<Action> {
        match key.code {
            KeyCode::Char('c') => {
                self.prompt_comment();
                return Vec::new();
            }
            KeyCode::Char('x') => {
                self.delete_comment();
                return Vec::new();
            }
            KeyCode::Char('v') => {
                self.toggle_viewed();
                return Vec::new();
            }
            KeyCode::Char('f') => {
                self.diff_files = !self.diff_files;
                return Vec::new();
            }
            KeyCode::Char('s') => return self.send_review(),
            KeyCode::Char('R') => {
                return self
                    .diff
                    .iter()
                    .map(|d| Action::Send(ClientMsg::Diff { pane: d.pane }))
                    .collect();
            }
            _ => {}
        }
        let page = self.focused_size().rows.max(1);
        let page = usize::from(page);
        let Some(diff) = self.diff.as_mut() else {
            self.leave_review();
            return Vec::new();
        };
        let rows = isize::try_from(page).unwrap_or(isize::MAX);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => diff.move_by(-1, page),
            KeyCode::Down | KeyCode::Char('j') => diff.move_by(1, page),
            KeyCode::PageUp => diff.move_by(-rows, page),
            KeyCode::PageDown => diff.move_by(rows, page),
            KeyCode::Char('w') => diff.set_split(!diff.split, page),
            KeyCode::Char('g') => diff.move_to(0, page),
            KeyCode::Char('G') => {
                diff.move_to(diff.visible.last().copied().unwrap_or(0), page);
            }
            KeyCode::Char(c @ (']' | '[')) => {
                if let Some(row) = diff.file_row(c == ']') {
                    diff.move_to(row, page);
                }
            }
            _ => {}
        }
        match key.code {
            // There is nothing under a folded header to take a range of.
            KeyCode::Char(' ') if diff.anchor.is_none() && diff.is_fold(diff.cursor) => {}
            KeyCode::Char(' ') => {
                diff.anchor = match diff.anchor {
                    Some(_) => None,
                    None => Some(diff.cursor),
                };
            }
            KeyCode::Char('m') => self.mode = Mode::Confirm(Pending::Merge(diff.pane)),
            KeyCode::Esc if diff.anchor.is_some() => diff.anchor = None,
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
            Pending::Resolve(pane) => return self.send_conflicts(pane).into_iter().collect(),
            Pending::Update(pane) => ClientMsg::Update { pane },
            Pending::Merge(pane) => ClientMsg::Merge { pane },
            Pending::Discard(pane) => ClientMsg::Discard { pane },
            Pending::CleanUpPr(pane) => ClientMsg::CleanUpPr { pane },
            Pending::ClosePane(pane) => ClientMsg::Close { pane },
            Pending::CloseWorkspace(workspace) => ClientMsg::CloseWorkspace { workspace },
            Pending::Quit => ClientMsg::Shutdown,
        };
        vec![Action::Send(msg)]
    }

    /// Asks to confirm `pending` if nothing else is going on in its agent's
    /// pane; otherwise, and for a shell, only names the conflicted files.
    fn offer(&mut self, pending: Pending, pane: PaneId, files: &[String], what: &str) {
        let agent = self
            .panes
            .iter()
            .any(|p| p.info.id == pane && !is_shell(&p.info));
        if agent && self.mode == Mode::Normal && self.focused == Some(pane) {
            self.mode = Mode::Confirm(pending);
        } else {
            self.set_flash(format!("{what} conflict in {}", files.join(", ")));
        }
    }

    /// Pastes the prompt about a pane's conflicts into its agent.
    fn send_conflicts(&mut self, pane: PaneId) -> Option<Action> {
        let entry = self.panes.iter().find(|p| p.info.id == pane)?;
        let base = entry.info.base.as_ref();
        let Some(base) = base.filter(|b| !b.conflicts.is_empty()) else {
            self.set_flash("no conflicts left");
            return None;
        };
        let prompt = review::conflict_prompt(&base.branch, &base.conflicts);
        self.paste_to_agent(pane, &prompt, "conflict prompt")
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
        // Ctrl-Up/Down switch agents without the prefix, so agents never see them.
        if key.modifiers == KeyModifiers::CONTROL {
            match key.code {
                KeyCode::Up => {
                    self.focus_offset(-1);
                    return Vec::new();
                }
                KeyCode::Down => {
                    self.focus_offset(1);
                    return Vec::new();
                }
                _ => {}
            }
        }
        if key.code == KeyCode::Enter && key.modifiers.is_empty() && self.workspace_empty() {
            self.open_spawn(0, None);
            return Vec::new();
        }
        let Some(entry) = self.focused_entry() else {
            return Vec::new();
        };
        if entry.info.state.is_exited() {
            let pane = entry.info.id;
            let fresh = match key.code {
                KeyCode::Char('r') if key.modifiers.is_empty() => Some(false),
                KeyCode::Char('R') if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                    Some(true)
                }
                _ => None,
            };
            if let Some(fresh) = fresh
                && view::shows_exit_card(self, pane)
            {
                return vec![Action::Send(ClientMsg::Restart { pane, fresh })];
            }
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

    /// Opens the new agent form with the profile at index `profile` chosen,
    /// or says why there is none.
    fn open_spawn(&mut self, profile: usize, split: Option<(PaneId, Dir)>) {
        if self.profiles.is_empty() {
            self.set_flash("the server offers no agent profiles");
        } else {
            // Opening the form asks again: the folder may have changed since.
            self.launch = None;
            self.spawn = Some(SpawnForm::new(
                profile,
                self.spawn_worktree,
                split,
                self.default_folder(),
            ));
            self.mode = Mode::Spawn;
        }
    }

    /// Where a new agent starts unless the form says otherwise: the focused
    /// pane's folder, else the workspace's, else the one octo was launched
    /// from.
    pub(crate) fn default_folder(&self) -> Option<String> {
        let pane = self
            .focused_entry()
            .filter(|p| p.info.workspace == self.current)
            .and_then(|p| {
                let cwd = p.info.cwd.as_deref()?;
                // From its own worktree, start in the repository instead.
                Some(match p.info.branch {
                    Some(_) => paths::main_repo(cwd),
                    None => cwd,
                })
            });
        let workspace = self
            .workspaces
            .iter()
            .find(|w| w.id == self.current)
            .and_then(|w| w.cwd.as_deref());
        pane.or(workspace)
            .or(self.cwd.as_deref())
            .map(str::to_owned)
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
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down
                if self.split_count() > 1 =>
            {
                let side = match key.code {
                    KeyCode::Left => Side::Left,
                    KeyCode::Right => Side::Right,
                    KeyCode::Up => Side::Up,
                    _ => Side::Down,
                };
                if key.modifiers.contains(KeyModifiers::SHIFT) {
                    self.resize_focused(side);
                } else {
                    self.focus_side(side);
                }
            }
            KeyCode::Right | KeyCode::Down => self.focus_offset(1),
            KeyCode::Left | KeyCode::Up => self.focus_offset(-1),
            KeyCode::Char(d @ '1'..='9') => {
                let idx = usize::from(d as u8 - b'1');
                if let Some(id) = self.workspaces.get(idx).map(|w| w.id) {
                    self.switch_workspace(id);
                }
            }
            KeyCode::Char(':') => self.open_palette(),
            KeyCode::Char(c) => {
                if let Some(command) = Command::from_key(c) {
                    return self.run_command(command);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn run_command(&mut self, command: Command) -> Vec<Action> {
        match command {
            Command::Spawn => self.open_spawn(0, None),
            Command::Issues => return self.open_issues(),
            Command::SplitRight => self.open_split_pick(Dir::Right),
            Command::SplitDown => self.open_split_pick(Dir::Down),
            Command::Unsplit => self.unsplit(),
            Command::Next => self.focus_offset(1),
            Command::Prev => self.focus_offset(-1),
            Command::NewWorkspace => {
                self.awaiting_workspace = true;
                return vec![Action::Send(ClientMsg::CreateWorkspace {
                    name: None,
                    cwd: None,
                })];
            }
            Command::Restart => {
                if let Some(entry) = self.focused_entry() {
                    let pane = entry.info.id;
                    if entry.info.state.is_exited() {
                        return vec![Action::Send(ClientMsg::Restart { pane, fresh: false })];
                    }
                    self.set_flash("only an exited agent can restart");
                }
            }
            Command::SortSidebar => {
                self.sidebar_order = match self.sidebar_order {
                    SidebarOrder::Created => SidebarOrder::Attention,
                    SidebarOrder::Attention => SidebarOrder::Created,
                };
            }
            Command::Pin => {
                if let Some(pane) = self.focused {
                    return self.toggle_pin(pane);
                }
            }
            Command::Rename => {
                if let Some(pane) = self.focused {
                    self.prompt_rename_pane(pane);
                }
            }
            Command::RenameWorkspace => {
                self.input.clear();
                self.mode = Mode::Prompt(PromptFor::Rename(self.current));
            }
            Command::CloseWorkspace => {
                if self.workspaces.len() < 2 {
                    self.set_flash("can't close the last workspace");
                } else {
                    self.mode = Mode::Confirm(Pending::CloseWorkspace(self.current));
                }
            }
            Command::PrevWorkspace => self.workspace_offset(-1),
            Command::NextWorkspace => self.workspace_offset(1),
            Command::OldestWaiting => self.focus_next_waiting(),
            Command::QueuePrompt => {
                if let Some(pane) = self.focused {
                    self.open_queue(pane);
                }
            }
            Command::ClearQueue => {
                if let Some(entry) = self.focused_entry() {
                    let pane = entry.info.id;
                    if entry.info.queued.is_empty() {
                        self.set_flash("nothing is queued");
                    } else {
                        return vec![Action::Send(ClientMsg::ClearQueue { pane })];
                    }
                }
            }
            Command::Overview => {
                let selected = self
                    .focused
                    .and_then(|f| self.overview_order().iter().position(|&id| id == f))
                    .unwrap_or(0);
                self.mode = Mode::Overview { selected };
            }
            Command::Board => {
                self.mode = Mode::Board {
                    selected: self.focused,
                };
            }
            Command::Files => self.mode = Mode::Files { selected: 0 },
            Command::CatchUp => {
                if let Some(pane) = self.focused {
                    return vec![Action::Send(ClientMsg::CatchUp { pane })];
                }
            }
            Command::Away => {
                if self.away_rows().is_empty() {
                    self.set_flash("nothing new");
                } else {
                    self.mode = Mode::Away { selected: 0 };
                }
            }
            Command::GoTo if self.has_workspace_cards() => {
                self.mode = Mode::WorkspaceCards {
                    selected: self.current,
                };
            }
            Command::GoTo => {
                self.mode = Mode::Navigator {
                    selected: self
                        .focused
                        .map_or(NavRow::Workspace(self.current), NavRow::Pane),
                };
            }
            Command::Sidebar => self.wide_sidebar = !self.wide_sidebar,
            Command::Theme => self.open_theme_pick(),
            Command::PhoneView => {
                self.mode = Mode::PhoneView;
                if self.web_on() {
                    return vec![self.pair_msg()];
                }
            }
            Command::Help => self.mode = Mode::Help { scroll: 0 },
            Command::Zoom => self.zoomed = !self.zoomed,
            Command::Scroll => {
                if self.focused.is_some() {
                    self.mode = Mode::Scroll;
                    return if self.mouse {
                        Vec::new()
                    } else {
                        vec![Action::SetMouseCapture(true)]
                    };
                }
            }
            Command::Close => {
                if let Some(pane) = self.focused {
                    return vec![Action::Send(ClientMsg::Close { pane })];
                }
            }
            Command::Diff => {
                if let Some(pane) = self.focused_worktree() {
                    return vec![Action::Send(ClientMsg::Diff { pane })];
                }
            }
            Command::Merge => {
                if let Some(pane) = self.focused_worktree() {
                    self.mode = Mode::Confirm(Pending::Merge(pane));
                }
            }
            Command::Update => {
                if let Some(pane) = self.focused_worktree() {
                    let conflicts = self
                        .focused_entry()
                        .and_then(|e| e.info.base.as_ref())
                        .map(|b| b.conflicts.clone())
                        .unwrap_or_default();
                    if conflicts.is_empty() {
                        return vec![Action::Send(ClientMsg::Update { pane })];
                    }
                    self.offer(Pending::Resolve(pane), pane, &conflicts, "update");
                }
            }
            Command::PullRequest => {
                if let Some(pane) = self.focused_worktree()
                    && let Some(entry) = self.focused_entry()
                {
                    if entry.info.pr.is_some() {
                        return vec![self.open_pr(pane, None)];
                    }
                    self.input = entry.info.name.clone();
                    self.mode = Mode::Prompt(PromptFor::PullRequest(pane));
                }
            }
            Command::FollowUp => return self.follow_up_pr(),
            Command::Discard => {
                if let Some(pane) = self.focused_worktree() {
                    self.mode = Mode::Confirm(Pending::Discard(pane));
                }
            }
            Command::Quit => self.mode = Mode::Confirm(Pending::Quit),
            Command::Detach => return vec![Action::Detach],
        }
        Vec::new()
    }

    /// The request to start the agent `form` describes in the current
    /// workspace.
    fn spawn_request(&self, form: &SpawnForm) -> Option<SpawnRequest> {
        let profile = self.profiles.get(form.profile)?;
        Some(SpawnRequest {
            cwd: form.folder(self.home.as_deref()),
            workspace: Some(self.current),
            worktree: form.worktree,
            name: form.name(),
            prompt: form.prompt(),
            ..SpawnRequest::profile(profile.clone())
        })
    }

    /// Opens the split picker for the focused pane.
    pub(crate) fn open_split_pick(&mut self, dir: Dir) {
        if self.focused.is_some() {
            self.mode = Mode::SplitPick { dir, selected: 0 };
        }
    }

    fn on_key_split_pick(&mut self, key: KeyEvent, dir: Dir, selected: usize) -> Vec<Action> {
        let len = self.split_choices().len();
        let set = |app: &mut App, selected: usize| {
            app.mode = Mode::SplitPick { dir, selected };
        };
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => set(self, (selected + len - 1) % len.max(1)),
            KeyCode::Down | KeyCode::Char('j') => set(self, (selected + 1) % len.max(1)),
            KeyCode::Enter => self.choose_split(dir, selected),
            KeyCode::Char(d @ '1'..='9') => self.choose_split(dir, usize::from(d as u8 - b'1')),
            KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    fn choose_split(&mut self, dir: Dir, index: usize) {
        self.mode = Mode::Normal;
        let (Some(at), Some(choice)) = (self.focused, self.split_choices().get(index).copied())
        else {
            return;
        };
        match choice {
            SplitChoice::Pane(id) => self.show_split(id, at, dir),
            SplitChoice::New(profile) => self.open_spawn(profile, Some((at, dir))),
        }
    }

    /// Opens the issue picker and asks for the issues of the repository a new
    /// agent would start in.
    fn open_issues(&mut self) -> Vec<Action> {
        let cwd = self.default_folder();
        self.issues = Some(IssuePicker::new(cwd.clone()));
        self.mode = Mode::Issues;
        vec![Action::Send(ClientMsg::ListIssues { cwd })]
    }

    fn close_issues(&mut self) {
        self.issues = None;
        self.mode = Mode::Normal;
    }

    /// Goes from the picker to the new agent form, with the issues attached.
    fn open_issue_spawn(&mut self) {
        let Some(picker) = &self.issues else {
            return;
        };
        let issues = picker.picked();
        if issues.is_empty() {
            return;
        }
        if self.profiles.is_empty() {
            self.set_flash("the server offers no agent profiles");
            return;
        }
        let folder = picker.folder().map(str::to_owned);
        self.issues = None;
        self.spawn = Some(SpawnForm::for_issues(0, folder, issues));
        self.mode = Mode::Spawn;
    }

    fn on_key_issues(&mut self, key: KeyEvent) -> Vec<Action> {
        let Some(picker) = self.issues.as_mut() else {
            self.mode = Mode::Normal;
            return Vec::new();
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Esc => self.close_issues(),
            KeyCode::Enter => self.open_issue_spawn(),
            KeyCode::Up => picker.move_by(-1),
            KeyCode::Down => picker.move_by(1),
            KeyCode::Char('p') if ctrl => picker.move_by(-1),
            KeyCode::Char('n') if ctrl => picker.move_by(1),
            KeyCode::Backspace => picker.backspace(),
            KeyCode::Char(' ') => picker.toggle(),
            KeyCode::Char(c) if !ctrl && !alt => picker.type_char(c),
            _ => {}
        }
        Vec::new()
    }

    fn on_key_spawn(&mut self, key: KeyEvent) -> Vec<Action> {
        let len = self.profiles.len().max(1);
        let welcome = self.workspace_empty();
        let Some(form) = self.spawn.as_mut() else {
            self.mode = Mode::Normal;
            return Vec::new();
        };
        if std::mem::take(&mut form.prefixed) {
            if key.code != KeyCode::Char('I') {
                return Vec::new();
            }
            if !form.task.trim().is_empty() {
                self.set_flash("clear the task to pick issues");
                return Vec::new();
            }
            self.spawn = None;
            return self.open_issues();
        }
        // The welcome screen offers its issues while the form covers it.
        if welcome && form.issues.is_empty() && self.prefix.matches(&key) {
            form.prefixed = true;
            return Vec::new();
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Char('j') if ctrl => form.newline(),
            KeyCode::Char('n') if ctrl => return self.send_spawn(true),
            KeyCode::Char('u') if ctrl => form.clear_field(),
            KeyCode::Enter if alt || shift => form.newline(),
            KeyCode::Enter => return self.send_spawn(false),
            KeyCode::BackTab | KeyCode::Up => form.prev_field(),
            KeyCode::Tab if shift => form.prev_field(),
            KeyCode::Tab | KeyCode::Down => form.next_field(),
            KeyCode::Left => form.profile = (form.profile + len - 1) % len,
            KeyCode::Right => form.profile = (form.profile + 1) % len,
            KeyCode::Backspace => form.backspace(),
            KeyCode::Char(c) if !ctrl && !alt => {
                if c == ' ' && form.field == Field::Worktree {
                    form.worktree = !form.worktree;
                } else {
                    form.type_char(c);
                }
            }
            KeyCode::Esc => {
                self.spawn = None;
                self.mode = Mode::Normal;
            }
            _ => {}
        }
        Vec::new()
    }

    /// Starts the agent of the form, closing it unless `keep_open`, which
    /// leaves it ready for another task.
    fn send_spawn(&mut self, keep_open: bool) -> Vec<Action> {
        let Some(mut form) = self.spawn.take() else {
            return Vec::new();
        };
        let Some(req) = self.spawn_request(&form) else {
            self.mode = Mode::Normal;
            return Vec::new();
        };
        if !form.issues.is_empty() {
            // Not kept in `sent_spawns`: errors don't say which request they
            // answer, and reopening the wrong issue would start it twice.
            self.mode = Mode::Normal;
            return form
                .issues
                .iter()
                .map(|&issue| {
                    Action::Send(ClientMsg::Spawn(SpawnRequest {
                        issue: Some(issue),
                        ..req.clone()
                    }))
                })
                .collect();
        }
        self.spawn_worktree = form.worktree;
        self.sent_spawns.push_back(form.clone());
        if let Some(split) = form.split.take() {
            self.pending_split = Some(split);
        }
        if keep_open {
            form.task.clear();
            form.name = None;
            form.field = Field::Task;
            self.spawn = Some(form);
        } else {
            self.mode = Mode::Normal;
        }
        vec![Action::Send(ClientMsg::Spawn(req))]
    }
}

#[cfg(test)]
mod tests {
    use octo_protocol::{AgentState, CheckFailure, DiffStat, FileTouch, PrStatus, PullRequest};

    use super::*;
    use crate::split::Dir;

    fn info(id: u32, state: AgentState) -> PaneInfo {
        PaneInfo {
            id: PaneId(id),
            workspace: WorkspaceId(1),
            name: format!("p{id}"),
            profile: "shell".into(),
            command: vec!["sh".into()],
            cwd: None,
            state,
            title: None,
            branch: None,
            changes: None,
            base: None,
            overlaps: Vec::new(),
            pr: None,
            pr_status: None,
            restored: false,
            state_since: 0,
            spawned_at: 0,
            activity: None,
            todos: None,
            subagents: Vec::new(),
            queued: Vec::new(),
            usage: None,
            touched: Vec::new(),
            changed_files: Vec::new(),
            issue: None,
            order: 0,
            pinned: false,
        }
    }

    fn ws(id: u32, name: &str) -> WorkspaceInfo {
        WorkspaceInfo {
            id: WorkspaceId(id),
            name: name.into(),
            cwd: None,
            order: id,
        }
    }

    fn in_ws(id: u32, workspace: u32, state: AgentState) -> PaneInfo {
        PaneInfo {
            workspace: WorkspaceId(workspace),
            ..info(id, state)
        }
    }

    #[test]
    fn exit_card_keys_restart_only_while_the_card_shows() {
        let mut a = app(vec![info(1, AgentState::Exited { code: Some(0) })]);
        let restart = |fresh| {
            vec![Action::Send(ClientMsg::Restart {
                pane: PaneId(1),
                fresh,
            })]
        };
        assert!(a.on_key(press(KeyCode::Char('r'))).is_empty(), "not drawn");

        let draw_at = |a: &mut App, rows, cols| {
            let size = Size { rows, cols };
            let pane = PaneId(1);
            a.set_sizes(size, vec![PaneSize { pane, size }]);
        };
        draw_at(&mut a, 20, 80);
        assert_eq!(a.on_key(press(KeyCode::Char('r'))), restart(false));
        assert_eq!(a.on_key(press(KeyCode::Char('R'))), restart(true));
        let shifted = KeyEvent::new(KeyCode::Char('R'), KeyModifiers::SHIFT);
        assert_eq!(a.on_key(shifted), restart(true));
        assert!(a.on_key(ctrl('r')).is_empty());
        assert!(a.on_key(press(KeyCode::Char('x'))).is_empty());

        draw_at(&mut a, 4, 80);
        assert!(a.on_key(press(KeyCode::Char('r'))).is_empty(), "no card");
        assert!(a.flash().is_some_and(|f| f.contains("has exited")));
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
                away: None,
            },
            Some("/repo".into()),
            Prefix::default(),
            false,
        )
    }

    fn open_navigator(a: &mut App) {
        a.on_key(a.prefix.key());
        a.on_key(press(KeyCode::Char('g')));
    }

    #[test]
    fn launch_is_asked_once_per_folder() {
        let mut a = app(Vec::new());
        let asks = |cwd: &str| {
            vec![
                Action::Send(ClientMsg::RepoInfo { cwd: cwd.into() }),
                Action::Send(ClientMsg::GithubInfo { cwd: cwd.into() }),
            ]
        };
        a.tick();
        assert_eq!(a.take_actions(), asks("/repo"));
        a.tick();
        assert!(a.take_actions().is_empty());

        a.on_server(ServerMsg::WorkspaceUpdated(WorkspaceInfo {
            cwd: Some("/other".into()),
            ..ws(1, "main")
        }));
        a.tick();
        assert_eq!(a.take_actions(), asks("/other"));

        a.open_spawn(0, None);
        assert_eq!(a.launch, None);
        a.tick();
        assert_eq!(a.take_actions(), asks("/other"));
    }

    #[test]
    fn launch_keeps_only_replies_for_its_folder() {
        let mut a = app(Vec::new());
        a.tick();
        let repo = |cwd: &str| ServerMsg::RepoInfo {
            cwd: cwd.into(),
            info: RepoInfo::default(),
        };
        let github = |cwd: &str| ServerMsg::GithubInfo {
            cwd: cwd.into(),
            status: GithubStatus::OpenIssues(4),
        };
        a.on_server(repo("/old"));
        a.on_server(github("/old"));
        let launch = a.launch.as_ref().unwrap();
        assert_eq!((&launch.repo, &launch.github), (&None, &None));

        a.on_server(repo("/repo"));
        a.on_server(github("/repo"));
        let launch = a.launch.as_ref().unwrap();
        assert_eq!(launch.repo, Some(RepoInfo::default()));
        assert_eq!(launch.github, Some(GithubStatus::OpenIssues(4)));
    }

    #[test]
    fn launch_clears_when_a_pane_appears() {
        let mut a = app(Vec::new());
        a.tick();
        a.take_actions();
        a.on_server(ServerMsg::PaneAdded(info(1, AgentState::Idle)));
        a.tick();
        assert_eq!(a.launch, None);
        assert!(!a.take_actions().iter().any(|x| matches!(
            x,
            Action::Send(ClientMsg::RepoInfo { .. } | ClientMsg::GithubInfo { .. })
        )));
    }

    #[test]
    fn prefix_i_picks_issues_from_the_welcome_form() {
        let mut a = app(Vec::new());
        a.on_key(prefix());
        let actions = a.on_key(press(KeyCode::Char('I')));
        assert_eq!(a.mode, Mode::Issues);
        assert_eq!(a.spawn, None);
        assert!(matches!(
            actions.as_slice(),
            [Action::Send(ClientMsg::ListIssues { .. })]
        ));
    }

    #[test]
    fn prefix_i_keeps_a_typed_task() {
        let mut a = app(Vec::new());
        a.on_key(press(KeyCode::Char('x')));
        a.on_key(prefix());
        assert!(a.on_key(press(KeyCode::Char('I'))).is_empty());
        assert_eq!(a.mode, Mode::Spawn);
        assert_eq!(a.spawn.as_ref().unwrap().task, "x");
        assert_eq!(a.flash(), Some("clear the task to pick issues"));
    }

    #[test]
    fn prefix_i_needs_the_prefix_right_before_it() {
        let mut a = app(Vec::new());
        a.on_key(prefix());
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Spawn, "swallowed");
        a.on_key(press(KeyCode::Char('I')));
        assert_eq!(a.spawn.as_ref().unwrap().task, "I");
    }

    #[test]
    fn prefix_i_is_ignored_by_a_form_over_panes() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.open_spawn(0, None);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('I')));
        assert_eq!(a.spawn.as_ref().unwrap().task, "I");
    }

    #[test]
    fn issue_picker_opens_lists_and_closes() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.on_key(prefix());
        let actions = a.on_key(press(KeyCode::Char('I')));
        assert_eq!(a.mode, Mode::Issues);
        assert!(matches!(
            actions.as_slice(),
            [Action::Send(ClientMsg::ListIssues { .. })]
        ));
        a.on_server(ServerMsg::Issues {
            issues: vec![issue(142), issue(150)],
        });
        a.on_key(press(KeyCode::Char(' ')));
        a.on_key(press(KeyCode::Down));
        a.on_key(press(KeyCode::Char(' ')));
        assert_eq!(a.issues.as_ref().unwrap().picked(), [142, 150]);
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.issues, None);
    }

    #[test]
    fn issue_picker_closes_with_a_flash_when_listing_fails() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.run_command(Command::Issues);
        a.on_server(ServerMsg::Error {
            message: "gh is not logged in".into(),
        });
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.issues, None);
        assert!(format!("{:?}", a.flash()).contains("gh is not logged in"));
    }

    #[test]
    fn issue_picker_spawns_one_agent_per_issue() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.run_command(Command::Issues);
        a.on_server(ServerMsg::Issues {
            issues: vec![issue(142), issue(150)],
        });
        a.on_key(press(KeyCode::Char(' ')));
        a.on_key(press(KeyCode::Down));
        a.on_key(press(KeyCode::Char(' ')));
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Spawn);
        assert_eq!(a.spawn.as_ref().unwrap().issues, [142, 150]);
        a.on_key(press(KeyCode::Char('x')));
        let sent: Vec<_> = a
            .on_key(press(KeyCode::Enter))
            .into_iter()
            .map(|action| match action {
                Action::Send(ClientMsg::Spawn(req)) => req,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(
            sent.iter().map(|r| r.issue).collect::<Vec<_>>(),
            [Some(142), Some(150)]
        );
        for req in sent {
            assert!(req.worktree);
            assert_eq!(req.name, None);
            assert_eq!(req.prompt.as_deref(), Some("x"));
        }
        assert_eq!(a.mode, Mode::Normal);
    }

    fn issue(number: u64) -> octo_protocol::IssueSummary {
        octo_protocol::IssueSummary {
            number,
            title: format!("issue {number}"),
            labels: Vec::new(),
            assignees: Vec::new(),
            updated: String::new(),
        }
    }

    #[test]
    fn theme_is_the_saved_one_unless_picking() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        let presets: Vec<_> = Theme::presets().collect();
        a.saved_theme = presets[1].1;
        assert_eq!(a.theme(), presets[1].1);
        a.mode = Mode::ThemePick { selected: 2 };
        assert_eq!(a.theme(), presets[2].1);
        a.mode = Mode::ThemePick {
            selected: presets.len(),
        };
        assert_eq!(a.theme(), presets[1].1);
        a.mode = Mode::Normal;
        assert_eq!(a.theme(), presets[1].1);
    }

    #[test]
    fn workspace_cards_data() {
        let changed = |mut p: PaneInfo, insertions, deletions| {
            p.changes = Some(DiffStat {
                files: 1,
                insertions,
                deletions,
            });
            p
        };
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Idle),
            changed(in_ws(3, 2, AgentState::Idle), 5, 2),
            changed(in_ws(4, 2, AgentState::Idle), 1, 1),
        ]);
        for (id, name) in [(2, "api"), (3, "empty")] {
            a.on_server(ServerMsg::WorkspaceAdded(ws(id, name)));
        }
        let (one, two, three) = (WorkspaceId(1), WorkspaceId(2), WorkspaceId(3));
        let leaves = |a: &App, id| a.workspace_splits(id).map(|t| t.leaves());

        // Current, never opened, empty.
        assert_eq!(leaves(&a, one), Some(vec![PaneId(1)]));
        assert_eq!(a.workspace_hidden(one), [PaneId(2)]);
        assert_eq!(leaves(&a, two), Some(vec![PaneId(3)]));
        assert_eq!(a.workspace_hidden(two), [PaneId(4)]);
        assert_eq!(leaves(&a, three), None);
        assert!(a.workspace_hidden(three).is_empty());
        assert_eq!(a.workspace_changes(one), (0, 0));
        assert_eq!(a.workspace_changes(two), (6, 3));

        // A visited one keeps the splits it was left with.
        a.switch_workspace(two);
        assert!(
            a.splits
                .as_mut()
                .unwrap()
                .split(PaneId(3), Dir::Right, PaneId(4))
        );
        a.switch_workspace(one);
        assert_eq!(leaves(&a, two), Some(vec![PaneId(3), PaneId(4)]));
        assert!(a.workspace_hidden(two).is_empty());
    }

    #[test]
    fn navigator_lists_panes_under_their_workspace() {
        let mut a = two_workspaces();
        a.on_server(ServerMsg::WorkspaceAdded(ws(3, "empty")));
        let w = |id| NavRow::Workspace(WorkspaceId(id));
        let p = |id| NavRow::Pane(PaneId(id));
        assert_eq!(
            a.navigator_rows(),
            vec![w(1), p(1), p(2), w(2), p(3), p(4), w(3)]
        );
        open_navigator(&mut a);
        assert_eq!(a.mode, Mode::Navigator { selected: p(1) });
    }

    #[test]
    fn navigator_goes_to_a_pane_in_another_workspace() {
        let mut a = two_workspaces();
        open_navigator(&mut a);
        for _ in 0..4 {
            a.on_key(press(KeyCode::Down));
        }
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.current, WorkspaceId(2));
        assert_eq!(a.focused(), Some(PaneId(4)));
    }

    #[test]
    fn navigator_goes_to_a_workspace_and_keeps_its_focus() {
        let mut a = two_workspaces();
        a.show(PaneId(4));
        a.show(PaneId(1));
        open_navigator(&mut a);
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.current, WorkspaceId(2));
        assert_eq!(a.focused(), Some(PaneId(4)));
    }

    #[test]
    fn navigator_closes_without_moving() {
        for code in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('g')] {
            let mut a = two_workspaces();
            open_navigator(&mut a);
            a.on_key(press(KeyCode::Down));
            a.on_key(press(code));
            assert_eq!(a.mode, Mode::Normal);
            assert_eq!(a.focused(), Some(PaneId(1)));
        }
    }

    #[test]
    fn navigator_selection_survives_changes() {
        let mut a = two_workspaces();
        a.show(PaneId(3));
        open_navigator(&mut a);
        let selected = |row| Mode::Navigator { selected: row };
        // Rows above the selection come and go: same row.
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        a.on_server(ServerMsg::PaneAdded(info(5, AgentState::Idle)));
        assert_eq!(a.mode, selected(NavRow::Pane(PaneId(3))));
        // The row itself goes: its workspace, then the current one.
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(3) });
        assert_eq!(a.mode, selected(NavRow::Workspace(WorkspaceId(2))));
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(4) });
        a.on_server(ServerMsg::WorkspaceRemoved {
            workspace: WorkspaceId(2),
        });
        assert_eq!(a.mode, selected(NavRow::Workspace(WorkspaceId(1))));
    }

    #[test]
    fn workspace_cards_keys() {
        let mut a = two_workspaces();
        for id in 3..=5 {
            a.on_server(ServerMsg::WorkspaceAdded(ws(id, "more")));
        }
        let cards = |id| Mode::WorkspaceCards {
            selected: WorkspaceId(id),
        };
        let list = |id| Mode::Navigator {
            selected: NavRow::Workspace(WorkspaceId(id)),
        };
        let keys = |a: &mut App, codes: &[KeyCode]| {
            for &code in codes {
                a.on_key(press(code));
            }
        };

        // Without room, `g` opens the list and `Tab` stays in it.
        open_navigator(&mut a);
        keys(&mut a, &[KeyCode::Tab]);
        assert!(matches!(a.mode, Mode::Navigator { .. }));
        keys(&mut a, &[KeyCode::Esc]);

        a.set_workspace_cols(3);
        open_navigator(&mut a);
        assert_eq!(a.mode, cards(1));
        // Five cards in rows of three.
        for (code, id) in [
            (KeyCode::Char('h'), 1),
            (KeyCode::Up, 1),
            (KeyCode::Char('l'), 2),
            (KeyCode::Right, 3),
            (KeyCode::Down, 5),
            (KeyCode::Char('j'), 5),
            (KeyCode::Char('k'), 2),
            (KeyCode::Left, 1),
        ] {
            keys(&mut a, &[code]);
            assert_eq!(a.mode, cards(id), "{code:?}");
        }
        // `Tab` swaps both ways, keeping the workspace.
        keys(&mut a, &[KeyCode::Right, KeyCode::Tab]);
        assert_eq!(a.mode, list(2));
        keys(&mut a, &[KeyCode::Down, KeyCode::Tab]);
        assert_eq!(a.mode, cards(2));
        keys(&mut a, &[KeyCode::Enter]);
        assert_eq!((&a.mode, a.current), (&Mode::Normal, WorkspaceId(2)));

        open_navigator(&mut a);
        keys(&mut a, &[KeyCode::Char('9')]);
        assert_eq!(a.mode, cards(2));
        keys(&mut a, &[KeyCode::Char('1')]);
        assert_eq!((&a.mode, a.current), (&Mode::Normal, WorkspaceId(1)));
        for code in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('g')] {
            open_navigator(&mut a);
            keys(&mut a, &[KeyCode::Right, code]);
            assert_eq!((&a.mode, a.current), (&Mode::Normal, WorkspaceId(1)));
        }

        // A closed workspace moves the selection to the current one.
        let close = |a: &mut App, id| {
            a.on_server(ServerMsg::WorkspaceRemoved {
                workspace: WorkspaceId(id),
            });
        };
        open_navigator(&mut a);
        keys(&mut a, &[KeyCode::Right]);
        close(&mut a, 2);
        assert_eq!(a.mode, cards(1));
        // No room any more: the list, on the same workspace.
        keys(&mut a, &[KeyCode::Right]);
        a.set_workspace_cols(0);
        assert_eq!(a.mode, list(3));
        a.set_workspace_cols(3);
        keys(&mut a, &[KeyCode::Tab]);
        // One workspace left: the list.
        for id in [4, 5, 3] {
            close(&mut a, id);
        }
        assert_eq!(a.mode, list(1));
    }

    #[test]
    fn split_pick_lists_hidden_agents_then_profiles() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Idle),
            in_ws(3, 2, AgentState::Idle),
        ]);
        assert_eq!(
            a.split_choices(),
            vec![
                SplitChoice::Pane(PaneId(2)),
                SplitChoice::New(0),
                SplitChoice::New(1)
            ]
        );
        a.open_split_pick(Dir::Right);
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(
            a.splits.as_ref().unwrap().leaves(),
            vec![PaneId(1), PaneId(2)]
        );
        assert_eq!(a.focused(), Some(PaneId(2)));
    }

    #[test]
    fn split_pick_escape_leaves_the_layout() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.open_split_pick(Dir::Down);
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
    }

    #[test]
    fn split_pick_new_agent_splits_when_it_arrives_in_either_order() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.open_split_pick(Dir::Right);
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(a.mode, Mode::Spawn);
        spawned(a.on_key(press(KeyCode::Enter)));
        a.on_server(ServerMsg::Spawned { pane: PaneId(2) });
        a.on_server(ServerMsg::PaneAdded(info(2, AgentState::Starting)));
        assert_eq!(
            a.splits.as_ref().unwrap().leaves(),
            vec![PaneId(1), PaneId(2)]
        );
        assert_eq!(a.focused(), Some(PaneId(2)));

        a.open_split_pick(Dir::Down);
        // The first agent is hidden no more, so the profiles come first.
        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Enter));
        a.on_server(ServerMsg::PaneAdded(info(3, AgentState::Starting)));
        a.on_server(ServerMsg::Spawned { pane: PaneId(3) });
        assert_eq!(a.splits.as_ref().unwrap().leaves().len(), 3);
        assert_eq!(a.focused(), Some(PaneId(3)));
    }

    #[test]
    fn split_pick_error_clears_the_pending_split() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.open_split_pick(Dir::Right);
        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Enter));
        a.on_server(ServerMsg::Error {
            message: "no".into(),
        });
        a.on_server(ServerMsg::PaneAdded(info(2, AgentState::Idle)));
        a.on_server(ServerMsg::Spawned { pane: PaneId(2) });
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(2)]);
    }

    #[test]
    fn split_pick_new_opens_the_form_for_that_profile() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.open_split_pick(Dir::Down);
        // `w` is no shortcut here any more.
        a.on_key(press(KeyCode::Char('w')));
        a.on_key(press(KeyCode::Char('2')));
        assert_eq!(a.mode, Mode::Spawn);
        assert_eq!(
            a.spawn,
            Some(SpawnForm::new(
                1,
                false,
                Some((PaneId(1), Dir::Down)),
                Some("/repo".into())
            ))
        );
        // A failed start keeps the split it was for.
        spawned(a.on_key(press(KeyCode::Enter)));
        fail(&mut a);
        assert_eq!(
            a.spawn.as_ref().unwrap().split,
            Some((PaneId(1), Dir::Down))
        );
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
    }

    #[test]
    fn split_pick_target_gone_falls_back_to_show() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.open_split_pick(Dir::Right);
        a.on_key(press(KeyCode::Down));
        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Enter));
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        a.on_server(ServerMsg::PaneAdded(info(3, AgentState::Idle)));
        a.on_server(ServerMsg::Spawned { pane: PaneId(3) });
        assert_eq!(a.focused(), Some(PaneId(3)));
        assert!(a.splits.as_ref().unwrap().contains(PaneId(3)));
    }

    #[test]
    fn prefix_pipe_and_dash_open_the_picker() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('|')));
        assert!(matches!(
            a.mode,
            Mode::SplitPick {
                dir: Dir::Right,
                ..
            }
        ));
        a.on_key(press(KeyCode::Esc));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('-')));
        assert!(matches!(a.mode, Mode::SplitPick { dir: Dir::Down, .. }));
    }

    #[test]
    fn prefix_arrows_move_between_splits_and_zero_removes() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.show_split(PaneId(2), PaneId(1), Dir::Right);
        assert_eq!(a.focused(), Some(PaneId(2)));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Left));
        assert_eq!(a.focused(), Some(PaneId(1)));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Right));
        assert_eq!(a.focused(), Some(PaneId(2)));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('0')));
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
        assert_eq!(a.focused(), Some(PaneId(1)));
        assert_eq!(a.panes.len(), 2);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('0')));
        assert!(a.flash().is_some());
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
    }

    #[test]
    fn prefix_arrows_with_one_split_keep_next_and_previous() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Down));
        assert_eq!(a.focused(), Some(PaneId(2)));
    }

    #[test]
    fn prefix_shift_arrows_resize() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.show_split(PaneId(2), PaneId(1), Dir::Right);
        let area = ratatui::layout::Rect::new(0, 0, 101, 40);
        let before = a.splits.as_ref().unwrap().areas(area)[0].1.width;
        a.on_key(prefix());
        a.on_key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
        let after = a.splits.as_ref().unwrap().areas(area)[0].1.width;
        assert_ne!(before, after);
    }

    #[test]
    fn switch_keeps_focus_per_workspace() {
        let mut a = two_workspaces();
        a.show(PaneId(2));
        a.zoomed = true;
        a.switch_workspace(WorkspaceId(2));
        assert_eq!(a.focused(), Some(PaneId(3)));
        assert!(!a.zoomed);
        a.show(PaneId(4));
        a.switch_workspace(WorkspaceId(1));
        assert_eq!(a.focused(), Some(PaneId(2)));
        assert!(a.zoomed);
        a.switch_workspace(WorkspaceId(2));
        assert_eq!(a.focused(), Some(PaneId(4)));
        a.on_server(ServerMsg::WorkspaceRemoved {
            workspace: WorkspaceId(2),
        });
        assert_eq!(a.current, WorkspaceId(1));
        assert_eq!(a.focused(), Some(PaneId(2)));
    }

    #[test]
    fn waiting_jumps_across_workspaces() {
        let mut a = two_workspaces();
        a.on_server(ServerMsg::PaneUpdated(in_ws(4, 2, AgentState::Waiting)));
        a.focus_next_waiting();
        assert_eq!(a.current, WorkspaceId(2));
        assert_eq!(a.focused(), Some(PaneId(4)));
        a.switch_workspace(WorkspaceId(1));
        a.mode = Mode::Overview { selected: 0 };
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.current, WorkspaceId(2));
        assert_eq!(a.focused(), Some(PaneId(4)));
    }

    #[test]
    fn only_current_workspace_is_on_screen() {
        let mut a = two_workspaces();
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
        a.switch_workspace(WorkspaceId(2));
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(3)]);
        // A pane that appears elsewhere doesn't steal focus.
        a.on_server(ServerMsg::PaneAdded(info(5, AgentState::Idle)));
        assert_eq!(a.focused(), Some(PaneId(3)));
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(3)]);
    }

    #[test]
    fn show_replaces_the_focused_leaf_or_focuses_a_visible_one() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Idle),
            info(3, AgentState::Idle),
        ]);
        a.splits
            .as_mut()
            .unwrap()
            .split(PaneId(1), Dir::Right, PaneId(2));
        a.show(PaneId(2));
        assert_eq!(a.focused(), Some(PaneId(2)));
        a.show(PaneId(3));
        assert_eq!(a.focused(), Some(PaneId(3)));
        assert_eq!(
            a.splits.as_ref().unwrap().leaves(),
            vec![PaneId(1), PaneId(3)]
        );
        a.show(PaneId(1));
        assert_eq!(
            a.splits.as_ref().unwrap().leaves(),
            vec![PaneId(1), PaneId(3)]
        );
        assert_eq!(a.focused(), Some(PaneId(1)));
    }

    #[test]
    fn new_agent_replaces_the_focused_leaf() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.pending_focus = Some(PaneId(3));
        a.on_server(ServerMsg::PaneAdded(info(3, AgentState::Idle)));
        assert_eq!(a.focused(), Some(PaneId(3)));
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(3)]);
    }

    #[test]
    fn removing_a_split_focuses_its_sibling() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.splits
            .as_mut()
            .unwrap()
            .split(PaneId(1), Dir::Right, PaneId(2));
        a.show(PaneId(2));
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
        assert_eq!(a.focused(), Some(PaneId(1)));
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
        // Lone leaf: the sidebar neighbour takes over.
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.focused(), None);
        assert!(a.splits.is_none());
    }

    #[test]
    fn removing_the_lone_leaf_falls_back_to_the_neighbour() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.focused(), Some(PaneId(2)));
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(2)]);
    }

    #[test]
    fn background_removal_prunes_saved_trees() {
        let mut a = two_workspaces();
        a.switch_workspace(WorkspaceId(2));
        a.splits
            .as_mut()
            .unwrap()
            .split(PaneId(3), Dir::Down, PaneId(4));
        a.switch_workspace(WorkspaceId(1));
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(4) });
        a.switch_workspace(WorkspaceId(2));
        assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(3)]);
        assert_eq!(a.focused(), Some(PaneId(3)));
        // A focused leaf removed in the background hands focus to its sibling.
        a.splits
            .as_mut()
            .unwrap()
            .split(PaneId(3), Dir::Down, PaneId(4));
        a.on_server(ServerMsg::PaneAdded(in_ws(4, 2, AgentState::Idle)));
        a.show(PaneId(4));
        a.switch_workspace(WorkspaceId(1));
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(4) });
        a.switch_workspace(WorkspaceId(2));
        assert_eq!(a.focused(), Some(PaneId(3)));
    }

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn prefix() -> KeyEvent {
        KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL)
    }

    fn welcome(panes: Vec<PaneInfo>, workspaces: Vec<WorkspaceInfo>) -> Welcome {
        Welcome {
            server_version: "new".into(),
            panes,
            workspaces,
            profiles: vec!["shell".into()],
            away: None,
        }
    }

    #[test]
    fn offline_keys_only_detach() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.go_offline("link down".into());
        for code in [KeyCode::Char('d'), KeyCode::Char('x'), KeyCode::Enter] {
            assert!(a.on_key(press(code)).is_empty());
        }
        // Another key between the prefix and `d` cancels the prefix.
        assert!(a.on_key(prefix()).is_empty());
        assert!(a.on_key(press(KeyCode::Char('x'))).is_empty());
        assert!(a.on_key(press(KeyCode::Char('d'))).is_empty());
        assert!(a.on_key(prefix()).is_empty());
        a.go_offline("still down".into());
        assert_eq!(a.on_key(press(KeyCode::Char('d'))), vec![Action::Detach]);
        assert_eq!(a.offline.as_deref(), Some("still down"));
    }

    #[test]
    fn offline_detaches_from_any_mode_and_drops_input() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.mode = Mode::Prompt(PromptFor::RenamePane(PaneId(1)));
        a.input = "half".into();
        a.go_offline("link down".into());
        assert!(a.on_paste("text".into()).is_empty());
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        assert!(a.on_mouse(click, None).is_empty());
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(a.input, "half");
        assert_eq!(a.mode, Mode::Prompt(PromptFor::RenamePane(PaneId(1))));
        a.on_key(prefix());
        assert_eq!(a.on_key(press(KeyCode::Char('d'))), vec![Action::Detach]);
    }

    #[test]
    fn offline_keeps_a_prefix_already_pressed() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.on_key(prefix());
        a.go_offline("link down".into());
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.on_key(press(KeyCode::Char('d'))), vec![Action::Detach]);
    }

    #[test]
    fn resync_follows_the_daemon_and_keeps_local_state() {
        let mut a = two_workspaces();
        a.show_split(PaneId(2), PaneId(1), Dir::Right);
        a.drafts.insert(PaneId(1), Vec::new());
        a.viewed.insert(PaneId(1), HashMap::new());
        let size = Size { rows: 20, cols: 80 };
        let sizes = vec![PaneSize {
            pane: PaneId(1),
            size,
        }];
        a.set_sizes(size, sizes.clone());
        a.pending_focus = Some(PaneId(9));
        a.go_offline("link down".into());

        let panes = vec![
            info(1, AgentState::Working),
            info(2, AgentState::Idle),
            in_ws(5, 3, AgentState::Idle),
        ];
        a.resync(welcome(panes, vec![ws(1, "main"), ws(3, "three")]));

        assert_eq!(a.offline, None);
        assert_eq!(a.server_version, "new");
        let ids: Vec<u32> = a.panes.iter().map(|p| p.info.id.0).collect();
        assert_eq!(ids, [1, 2, 5]);
        assert_eq!(a.panes[0].info.state, AgentState::Working);
        let spaces: Vec<u32> = a.workspaces.iter().map(|w| w.id.0).collect();
        assert_eq!(spaces, [1, 3]);
        assert_eq!(a.focused(), Some(PaneId(2)));
        let splits = a.splits.as_ref().unwrap();
        assert!(splits.contains(PaneId(1)) && splits.contains(PaneId(2)));
        assert!(a.drafts.contains_key(&PaneId(1)));
        assert!(a.viewed.contains_key(&PaneId(1)));
        assert_eq!(a.pending_focus, None);
        // The sizes are asked for again, as the daemon may have lost them.
        assert!(a.set_sizes(size, sizes).is_some());
    }

    #[test]
    fn resync_leaves_a_workspace_that_is_gone() {
        let mut a = two_workspaces();
        a.switch_workspace(WorkspaceId(2));
        a.go_offline("link down".into());
        a.resync(welcome(
            vec![info(1, AgentState::Idle)],
            vec![ws(1, "main")],
        ));
        assert_eq!(a.current, WorkspaceId(1));
        assert_eq!(a.focused(), Some(PaneId(1)));
    }

    #[test]
    fn resync_closes_a_loading_issue_picker() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.open_issues();
        a.go_offline("link down".into());
        a.resync(welcome(
            vec![info(1, AgentState::Idle)],
            vec![ws(1, "main")],
        ));
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.issues.is_none());
    }

    #[test]
    fn empty_session_opens_spawn_menu_and_spawns_in_cwd() {
        let mut a = app(vec![]);
        assert_eq!(a.mode, Mode::Spawn);
        assert_eq!(
            a.spawn,
            Some(SpawnForm::new(0, false, None, Some("/repo".into())))
        );
        a.on_key(press(KeyCode::Right));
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
    fn welcome_enter_opens_the_agent_list() {
        let spawn = Mode::Spawn;
        let mut a = app(vec![]);
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(a.mode, spawn);

        // An empty workspace next to one with a pane.
        let mut a = app(vec![in_ws(1, 1, AgentState::Idle)]);
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Normal);
        a.workspaces.push(ws(2, "other"));
        a.switch_workspace(WorkspaceId(2));
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(a.mode, spawn);
    }

    /// The one spawn request in `actions`.
    fn spawned(actions: Vec<Action>) -> SpawnRequest {
        match <[Action; 1]>::try_from(actions) {
            Ok([Action::Send(ClientMsg::Spawn(req))]) => req,
            other => panic!("expected spawn, got {other:?}"),
        }
    }

    #[test]
    fn spawn_form_sends_the_task_and_a_name() {
        let mut a = app(vec![]);
        // Former shortcuts type into the task, and Ctrl chars are not typed.
        type_text(&mut a, "jkwq1 go");
        a.on_key(ctrl('a'));
        let req = spawned(a.on_key(press(KeyCode::Enter)));
        assert_eq!(req.profile, "claude");
        assert_eq!(req.prompt.as_deref(), Some("jkwq1 go"));
        assert_eq!(req.name.as_deref(), Some("jkwq1-go"));
        assert_eq!((a.mode, a.spawn), (Mode::Normal, None));
    }

    #[test]
    fn spawn_form_adds_lines_without_starting() {
        let mut a = app(vec![]);
        type_text(&mut a, "a");
        assert!(a.on_key(ctrl('j')).is_empty());
        type_text(&mut a, "b");
        for modifiers in [KeyModifiers::ALT, KeyModifiers::SHIFT] {
            assert!(
                a.on_key(KeyEvent::new(KeyCode::Enter, modifiers))
                    .is_empty()
            );
        }
        type_text(&mut a, "c");
        let req = spawned(a.on_key(press(KeyCode::Enter)));
        assert_eq!(req.prompt.as_deref(), Some("a\nb\n\nc"));
    }

    #[test]
    fn spawn_form_takes_a_paste_and_starts_without_a_task() {
        let mut a = app(vec![]);
        assert!(a.on_paste("one\r\ntwo".into()).is_empty());
        assert_eq!(a.spawn.as_ref().unwrap().task, "one\ntwo");
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.spawn, None);
        a.on_key(press(KeyCode::Enter));
        let req = spawned(a.on_key(press(KeyCode::Enter)));
        assert_eq!((req.name, req.prompt), (None, None));
    }

    #[test]
    fn spawn_form_stays_open_on_ctrl_n() {
        let mut a = app(vec![]);
        type_text(&mut a, "first");
        a.on_key(press(KeyCode::Tab));
        a.on_key(press(KeyCode::Right));
        a.on_key(press(KeyCode::Tab));
        type_text(&mut a, "x");
        let req = spawned(a.on_key(ctrl('n')));
        assert_eq!(req.prompt.as_deref(), Some("first"));
        assert_eq!(req.name.as_deref(), Some("firstx"));
        assert_eq!(a.mode, Mode::Spawn);
        assert_eq!(
            a.spawn,
            Some(SpawnForm::new(1, false, None, Some("/repo".into())))
        );
    }

    #[test]
    fn spawn_form_remembers_the_worktree_choice() {
        let mut a = app(vec![]);
        a.on_key(press(KeyCode::BackTab));
        a.on_key(press(KeyCode::Char(' ')));
        assert!(spawned(a.on_key(press(KeyCode::Enter))).worktree);
        a.on_key(press(KeyCode::Enter));
        assert!(a.spawn.as_ref().unwrap().worktree);
        // A choice that was not sent is forgotten.
        a.on_key(press(KeyCode::Up));
        a.on_key(press(KeyCode::Char(' ')));
        a.on_key(press(KeyCode::Esc));
        a.on_key(press(KeyCode::Enter));
        assert!(a.spawn.as_ref().unwrap().worktree);
    }

    fn in_folder(id: u32, cwd: &str) -> PaneInfo {
        PaneInfo {
            cwd: Some(cwd.into()),
            ..info(id, AgentState::Idle)
        }
    }

    /// The folder a new agent would start in, asked from the prefix.
    fn spawn_folder(a: &mut App) -> Option<String> {
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('c')));
        spawned(a.on_key(press(KeyCode::Enter))).cwd
    }

    #[test]
    fn spawn_folder_is_the_focused_panes_before_the_workspaces() {
        let mut a = app(vec![in_folder(1, "/code/app")]);
        a.workspaces[0].cwd = Some("/start".into());
        assert_eq!(spawn_folder(&mut a).as_deref(), Some("/code/app"));
        a.panes[0].info.cwd = None;
        assert_eq!(spawn_folder(&mut a).as_deref(), Some("/start"));
    }

    #[test]
    fn spawn_folder_of_a_worktree_is_its_repository() {
        let worktree = "/code/app/.octo/worktrees/fix";
        let mut a = app(vec![PaneInfo {
            branch: Some("octo/fix".into()),
            ..in_folder(1, worktree)
        }]);
        assert_eq!(spawn_folder(&mut a).as_deref(), Some("/code/app"));
        // A shell that went there by itself stays.
        a.panes[0].info.branch = None;
        assert_eq!(spawn_folder(&mut a).as_deref(), Some(worktree));
    }

    #[test]
    fn spawn_folder_of_an_empty_workspace() {
        let mut a = app(vec![in_folder(1, "/code/app")]);
        a.on_server(ServerMsg::WorkspaceAdded(WorkspaceInfo {
            cwd: Some("/two".into()),
            ..ws(2, "two")
        }));
        a.switch_workspace(WorkspaceId(2));
        assert_eq!(spawn_folder(&mut a).as_deref(), Some("/two"));
    }

    #[test]
    fn spawn_folder_edited_is_sent_and_kept() {
        let mut a = app(vec![]);
        a.home = Some("/home/u".into());
        for _ in 0..3 {
            a.on_key(press(KeyCode::Tab));
        }
        a.on_key(ctrl('u'));
        type_text(&mut a, "~/code");
        let req = spawned(a.on_key(ctrl('n')));
        assert_eq!(req.cwd.as_deref(), Some("/home/u/code"));
        assert_eq!(a.spawn.as_ref().unwrap().folder.as_deref(), Some("~/code"));

        // A failed start brings its form back over what Ctrl-N left.
        type_text(&mut a, "task");
        a.on_key(press(KeyCode::Enter));
        // Both starts are answered.
        a.on_server(ServerMsg::Spawned { pane: PaneId(1) });
        a.on_server(ServerMsg::Spawned { pane: PaneId(1) });
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('c')));
        for _ in 0..3 {
            a.on_key(press(KeyCode::Tab));
        }
        type_text(&mut a, "/nope");
        spawned(a.on_key(ctrl('n')));
        fail(&mut a);
        assert_eq!(
            a.spawn.as_ref().unwrap().folder.as_deref(),
            Some("/repo/nope")
        );
        assert_eq!(a.spawn.as_ref().unwrap().field, Field::Folder);

        // But not over a folder edited since.
        spawned(a.on_key(ctrl('n')));
        a.on_key(press(KeyCode::Tab));
        a.on_key(press(KeyCode::Tab));
        a.on_key(press(KeyCode::Tab));
        type_text(&mut a, "2");
        fail(&mut a);
        assert_eq!(
            a.spawn.as_ref().unwrap().folder.as_deref(),
            Some("/repo/nope2")
        );
    }

    fn fail(a: &mut App) {
        a.on_server(ServerMsg::Error {
            message: "not a git repository".into(),
        });
    }

    #[test]
    fn spawn_error_brings_the_form_back() {
        let mut a = app(vec![]);
        type_text(&mut a, "task");
        a.on_key(press(KeyCode::Enter));
        fail(&mut a);
        assert_eq!(a.mode, Mode::Spawn);
        assert_eq!(a.spawn.as_ref().unwrap().task, "task");
        assert_eq!(a.flash(), Some("not a git repository"));

        // Over the blank form Ctrl-N leaves, too.
        a.on_key(ctrl('n'));
        fail(&mut a);
        assert_eq!(a.spawn.as_ref().unwrap().task, "task");

        // But never over something typed since.
        a.on_key(ctrl('n'));
        type_text(&mut a, "next");
        fail(&mut a);
        assert_eq!(a.spawn.as_ref().unwrap().task, "next");
        assert_eq!(a.flash(), Some("not a git repository"));
    }

    #[test]
    fn spawn_error_after_the_answer_brings_nothing_back() {
        let mut a = app(vec![]);
        a.on_key(press(KeyCode::Enter));
        a.on_server(ServerMsg::Spawned { pane: PaneId(1) });
        fail(&mut a);
        assert_eq!((a.mode, a.spawn), (Mode::Normal, None));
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
    fn update_available_keeps_only_a_newer_release() {
        let mut a = app(vec![]);
        for latest in [env!("CARGO_PKG_VERSION"), "0.0.1"] {
            a.on_server(ServerMsg::UpdateAvailable {
                latest: latest.into(),
            });
            assert_eq!(a.latest_version, None);
        }
        a.on_server(ServerMsg::UpdateAvailable {
            latest: "999.0.0".into(),
        });
        assert_eq!(a.latest_version.as_deref(), Some("999.0.0"));
    }

    fn web_status(reply: bool, devices: Vec<octo_protocol::WebDevice>) -> ServerMsg {
        ServerMsg::Web(WebStatus {
            enabled: true,
            reply,
            devices,
            ..Default::default()
        })
    }

    fn device(id: &str) -> octo_protocol::WebDevice {
        octo_protocol::WebDevice {
            id: id.into(),
            name: "Android · Chrome".into(),
            created_ms: 0,
            last_seen_ms: 0,
            reply: false,
        }
    }

    #[test]
    fn phone_view_opens_toggles_and_closes() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.on_key(prefix());
        assert!(a.on_key(press(KeyCode::Char('W'))).is_empty());
        assert_eq!(a.mode, Mode::PhoneView);

        let send = |m| Action::Send(m);
        let pair = |reply| send(ClientMsg::WebPair { reply });
        assert_eq!(
            a.on_key(press(KeyCode::Char('t'))),
            vec![send(ClientMsg::SetWeb { enabled: true }), pair(false)]
        );
        a.on_server(web_status(false, Vec::new()));
        assert_eq!(
            a.on_key(press(KeyCode::Char('t'))),
            vec![send(ClientMsg::SetWeb { enabled: false })]
        );
        assert_eq!(a.mode, Mode::PhoneView);

        for close in [KeyCode::Esc, KeyCode::Char('q')] {
            a.mode = Mode::PhoneView;
            assert_eq!(a.on_key(press(close)), vec![send(ClientMsg::WebCancelPair)]);
            assert_eq!(a.mode, Mode::Normal);
        }
    }

    #[test]
    fn phone_pairing_keys() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        let pair = |reply| vec![Action::Send(ClientMsg::WebPair { reply })];
        a.on_server(web_status(false, Vec::new()));
        a.on_key(prefix());
        assert_eq!(a.on_key(press(KeyCode::Char('W'))), pair(false));
        assert_eq!(a.on_key(press(KeyCode::Char('n'))), pair(false));
        // replies are off in config: `r` does nothing
        assert!(a.on_key(press(KeyCode::Char('r'))).is_empty());
        assert!(!a.pair_reply);
        a.on_server(web_status(true, Vec::new()));
        assert_eq!(a.on_key(press(KeyCode::Char('r'))), pair(true));
        assert!(a.pair_reply);
        assert_eq!(a.on_key(press(KeyCode::Char('n'))), pair(true));
        assert!(a.on_key(press(KeyCode::Char('d'))).is_empty());
        assert_eq!(a.mode, Mode::PhoneDevices { selected: 0 });
    }

    #[test]
    fn phone_devices_move_and_revoke() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.on_server(web_status(false, vec![device("aa"), device("bb")]));
        a.mode = Mode::PhoneDevices { selected: 0 };
        a.on_key(press(KeyCode::Char('j')));
        assert_eq!(a.mode, Mode::PhoneDevices { selected: 1 });
        a.on_key(press(KeyCode::Down));
        assert_eq!(a.mode, Mode::PhoneDevices { selected: 1 });
        a.on_key(press(KeyCode::Char('k')));
        assert_eq!(a.mode, Mode::PhoneDevices { selected: 0 });
        a.on_key(press(KeyCode::Down));
        assert_eq!(
            a.on_key(press(KeyCode::Char('x'))),
            vec![Action::Send(ClientMsg::WebRevoke {
                id: Some("bb".into())
            })]
        );
        assert_eq!(
            a.on_key(press(KeyCode::Char('X'))),
            vec![Action::Send(ClientMsg::WebRevoke { id: None })]
        );
        assert!(a.on_key(press(KeyCode::Esc)).is_empty());
        assert_eq!(a.mode, Mode::PhoneView);
    }

    #[test]
    fn typing_goes_to_focused_pane() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        assert_eq!(a.focused(), Some(PaneId(1)));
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
        assert_eq!(a.focused(), Some(PaneId(2)));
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
    fn help_opens_scrolls_and_closes() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        let open = |a: &mut App| {
            a.on_key(prefix());
            a.on_key(press(KeyCode::Char('?')));
            assert_eq!(a.mode, Mode::Help { scroll: 0 });
        };
        open(&mut a);
        a.help_bounds = (20, 8);
        let at = |a: &mut App, code| {
            assert!(
                a.on_key(press(code)).is_empty(),
                "nothing reaches the agent"
            );
            match a.mode {
                Mode::Help { scroll } => scroll,
                mode => panic!("left help: {mode:?}"),
            }
        };
        assert_eq!(at(&mut a, KeyCode::Char('k')), 0);
        assert_eq!(at(&mut a, KeyCode::Char('j')), 1);
        assert_eq!(at(&mut a, KeyCode::PageDown), 9);
        assert_eq!(at(&mut a, KeyCode::Char('G')), 20);
        assert_eq!(at(&mut a, KeyCode::Char('j')), 20);
        assert_eq!(at(&mut a, KeyCode::Char('k')), 19);
        assert_eq!(at(&mut a, KeyCode::Char('g')), 0);
        for close in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('?')] {
            a.on_key(press(close));
            assert_eq!(a.mode, Mode::Normal);
            open(&mut a);
        }
    }

    #[test]
    fn help_takes_the_mouse() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.mode = Mode::Help { scroll: 0 };
        a.help_bounds = (20, 8);
        let mouse = |a: &mut App, kind, target| {
            let ev = MouseEvent {
                kind,
                column: 0,
                row: 0,
                modifiers: KeyModifiers::NONE,
            };
            assert!(a.on_mouse(ev, target).is_empty());
            a.mode
        };
        assert_eq!(
            mouse(&mut a, MouseEventKind::ScrollDown, None),
            Mode::Help { scroll: 3 }
        );
        assert_eq!(
            mouse(&mut a, MouseEventKind::ScrollUp, None),
            Mode::Help { scroll: 0 }
        );
        let click = MouseEventKind::Down(MouseButton::Left);
        assert_eq!(mouse(&mut a, click, None), Mode::Help { scroll: 0 });
        assert_eq!(
            mouse(&mut a, click, Some(Target::HelpOutside)),
            Mode::Normal
        );
    }

    #[test]
    fn workspaces_follow_the_manual_order() {
        let mut a = two_workspaces();
        a.on_server(ServerMsg::WorkspaceAdded(ws(3, "three")));
        let listed = |a: &App| a.workspaces.iter().map(|w| w.id.0).collect::<Vec<_>>();
        // Workspace 3 takes the first place; the others shift right.
        for (id, order) in [(3, 1), (1, 2), (2, 3)] {
            a.on_server(ServerMsg::WorkspaceUpdated(WorkspaceInfo {
                order,
                ..ws(id, "moved")
            }));
        }
        assert_eq!(listed(&a), vec![3, 1, 2]);
        assert_eq!(a.current, WorkspaceId(1), "a move switches nothing");

        command(&mut a, '1');
        assert_eq!(a.current, WorkspaceId(3));
        command(&mut a, '3');
        assert_eq!(a.current, WorkspaceId(2));
        command(&mut a, ')');
        assert_eq!(a.current, WorkspaceId(3));
        command(&mut a, '(');
        assert_eq!(a.current, WorkspaceId(2));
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

    fn in_state(id: u32, state: AgentState, state_since: u64) -> PaneInfo {
        PaneInfo {
            state_since,
            spawned_at: 0,
            ..info(id, state)
        }
    }

    #[test]
    fn short_bursts_do_not_move_rows() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.sidebar_order = SidebarOrder::Attention;
        let now = octo_protocol::now_ms();
        a.on_server(ServerMsg::PaneUpdated(in_state(
            2,
            AgentState::Working,
            now,
        )));
        a.tick();
        assert_eq!(
            a.sidebar_groups(),
            [(SidebarGroup::Quiet, vec![PaneId(1), PaneId(2)])]
        );

        // The same burst, once it has lasted long enough.
        a.panes[1].info.state_since = now - GROUP_HOLD_MS;
        a.tick();
        assert_eq!(
            a.sidebar_groups(),
            [
                (SidebarGroup::Working, vec![PaneId(2)]),
                (SidebarGroup::Quiet, vec![PaneId(1)]),
            ]
        );
    }

    #[test]
    fn waiting_moves_a_row_at_once_and_is_held_after() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.sidebar_order = SidebarOrder::Attention;
        let now = octo_protocol::now_ms();
        a.on_server(ServerMsg::PaneUpdated(in_state(
            2,
            AgentState::Waiting,
            now,
        )));
        assert_eq!(
            a.sidebar_groups(),
            [
                (SidebarGroup::NeedsYou, vec![PaneId(2)]),
                (SidebarGroup::Quiet, vec![PaneId(1)]),
            ]
        );

        // Pane 2 is answered but not moved yet: it goes after the waiting one.
        a.on_server(ServerMsg::PaneUpdated(in_state(
            2,
            AgentState::Working,
            now,
        )));
        a.on_server(ServerMsg::PaneUpdated(in_state(
            1,
            AgentState::Waiting,
            now,
        )));
        assert_eq!(
            a.sidebar_groups(),
            [(SidebarGroup::NeedsYou, vec![PaneId(1), PaneId(2)])]
        );
    }

    #[test]
    fn pr_trouble_on_an_idle_pane_needs_you() {
        let mut pane = info(1, AgentState::Idle);
        pane.pr_status = Some(octo_protocol::PrStatus {
            state: PrState::Open,
            checks: PrChecks::Failing,
            changes_requested: false,
            approved: false,
        });
        assert_eq!(SidebarGroup::of(&pane), SidebarGroup::NeedsYou);
        pane.state = AgentState::Working;
        assert_eq!(SidebarGroup::of(&pane), SidebarGroup::Working);
    }

    fn pinned(id: u32, state: AgentState) -> PaneInfo {
        PaneInfo {
            pinned: true,
            ..info(id, state)
        }
    }

    #[test]
    fn pinned_panes_come_first_in_both_orders() {
        let mut a = app(vec![
            info(1, AgentState::Waiting),
            info(2, AgentState::Working),
            pinned(3, AgentState::Idle),
        ]);
        assert_eq!(ids(&a), [3, 1, 2]);
        a.sidebar_order = SidebarOrder::Attention;
        assert_eq!(
            a.sidebar_groups(),
            [
                (SidebarGroup::Pinned, vec![PaneId(3)]),
                (SidebarGroup::NeedsYou, vec![PaneId(1)]),
                (SidebarGroup::Working, vec![PaneId(2)]),
            ]
        );
    }

    #[test]
    fn pinned_waiting_pane_stays_under_pinned() {
        let mut a = app(vec![
            info(1, AgentState::Waiting),
            pinned(2, AgentState::Waiting),
        ]);
        a.sidebar_order = SidebarOrder::Attention;
        assert_eq!(
            a.sidebar_groups(),
            [
                (SidebarGroup::Pinned, vec![PaneId(2)]),
                (SidebarGroup::NeedsYou, vec![PaneId(1)]),
            ]
        );
    }

    #[test]
    fn pinned_panes_keep_the_manual_order() {
        // Pane 1 has waited longer, but pane 2 was put above it by hand.
        let waiting = |id, order, since| PaneInfo {
            order,
            state_since: since,
            ..pinned(id, AgentState::Waiting)
        };
        let mut a = app(vec![waiting(1, 2, 1), waiting(2, 1, 2)]);
        a.sidebar_order = SidebarOrder::Attention;
        assert_eq!(ids(&a), [2, 1]);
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
        a.show(PaneId(2));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('n')));
        assert_eq!(a.focused(), Some(PaneId(3)));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('n')));
        assert_eq!(a.focused(), Some(PaneId(1)));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('S')));
        assert_eq!(a.sidebar_order, SidebarOrder::Created);
    }

    #[test]
    fn sidebar_follows_the_manual_order() {
        let ordered = |id, order| PaneInfo {
            order,
            ..info(id, AgentState::Idle)
        };
        let mut a = app(vec![ordered(1, 1), ordered(2, 2), ordered(3, 3)]);
        for (id, order) in [(3, 1), (1, 2), (2, 3)] {
            a.on_server(ServerMsg::PaneUpdated(ordered(id, order)));
        }
        assert_eq!(ids(&a), [3, 1, 2]);

        a.show(PaneId(3));
        assert_eq!(a.focused_index(), Some(0));
        for (c, id) in [('n', 1), ('n', 2), ('n', 3), ('p', 2)] {
            a.on_key(prefix());
            a.on_key(press(KeyCode::Char(c)));
            assert_eq!(a.focused(), Some(PaneId(id)));
        }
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
    fn ctrl_up_and_down_switch_agents_without_the_prefix() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Idle),
            info(3, AgentState::Idle),
        ]);
        let go = |a: &mut App, code| {
            let actions = a.on_key(KeyEvent::new(code, KeyModifiers::CONTROL));
            let typed = actions
                .iter()
                .any(|x| matches!(x, Action::Send(ClientMsg::Input { .. })));
            assert!(!typed, "the agent must not get the key");
            a.focused
        };
        let first = a.focused;
        let second = go(&mut a, KeyCode::Down);
        assert_ne!(second, first);
        assert_eq!(go(&mut a, KeyCode::Up), first);
        // Up from the first agent wraps to the last.
        let last = go(&mut a, KeyCode::Up);
        assert_ne!(last, first);
        assert_ne!(last, second);
        assert_eq!(go(&mut a, KeyCode::Down), first);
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
        assert_eq!(a.focused(), Some(PaneId(3)));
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
            seen.push(a.focused());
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
        assert_eq!(a.focused(), Some(PaneId(3)));
    }

    #[test]
    fn files_view_moves_and_enter_focuses() {
        let now = octo_protocol::now_ms();
        let touched = |id, path: &str, ago| PaneInfo {
            touched: vec![FileTouch {
                path: path.into(),
                at: now - ago,
            }],
            ..info(id, AgentState::Idle)
        };
        let mut a = app(vec![touched(1, "a", 2000), touched(2, "b", 3000)]);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('F')));
        assert_eq!(a.mode, Mode::Files { selected: 0 });
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Down));
        assert_eq!(a.mode, Mode::Files { selected: 1 });
        // "b" moves to the top and stays selected.
        a.on_server(ServerMsg::PaneUpdated(touched(2, "b", 0)));
        assert_eq!(a.mode, Mode::Files { selected: 0 });
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused(), Some(PaneId(2)));
        for close in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('F')] {
            a.mode = Mode::Files { selected: 0 };
            a.on_key(press(close));
            assert_eq!(a.mode, Mode::Normal);
        }
    }

    fn app_back_from(away_ms: u64) -> App {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.away = Some(AwayDigest {
            since: 0,
            away_ms,
            panes: [1, 2]
                .map(|id| octo_protocol::AwayPane {
                    id: PaneId(id),
                    turns: 1,
                    waiting: false,
                    exited: false,
                    files: Vec::new(),
                    files_total: 0,
                    pr: None,
                })
                .into(),
        });
        a
    }

    #[test]
    fn away_opens_only_after_the_threshold() {
        let mut a = app_back_from(5 * 60_000 - 1);
        a.open_away_at_startup(5);
        assert_eq!(a.mode, Mode::Normal);
        let mut a = app_back_from(5 * 60_000);
        a.open_away_at_startup(0);
        assert_eq!(a.mode, Mode::Normal);
        a.open_away_at_startup(5);
        assert_eq!(a.mode, Mode::Away { selected: 0 });
    }

    #[test]
    fn away_moves_enter_focuses_and_reopens() {
        let mut a = app_back_from(0);
        a.run_command(Command::Away);
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Down));
        assert_eq!(a.mode, Mode::Away { selected: 1 });
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused(), Some(PaneId(2)));
        for close in [KeyCode::Esc, KeyCode::Char('q')] {
            a.run_command(Command::Away);
            a.on_key(press(close));
            assert_eq!(a.mode, Mode::Normal);
        }
        a.away = None;
        a.run_command(Command::Away);
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.flash(), Some("nothing new"));
    }

    #[test]
    fn overview_moves_and_enter_focuses() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Waiting),
            info(3, AgentState::Idle),
        ]);
        assert_eq!(a.focused(), Some(PaneId(1)));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('o')));
        // order: 2 (waiting), 1, 3; pane 1 is focused -> index 1
        assert_eq!(a.mode, Mode::Overview { selected: 1 });
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('j')));
        assert_eq!(a.mode, Mode::Overview { selected: 2 });
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused(), Some(PaneId(3)));
    }

    #[test]
    fn overview_moves_through_the_grid() {
        let mut a = app((1..=5).map(|i| info(i, AgentState::Idle)).collect());
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('o')));
        // Two rows: 0 1 2 over 3 4.
        a.overview_cols = 3;
        let mut go = |code| {
            a.on_key(press(code));
            match a.mode {
                Mode::Overview { selected } => selected,
                _ => panic!("left the overview"),
            }
        };
        assert_eq!(go(KeyCode::Up), 0);
        assert_eq!(go(KeyCode::Left), 0);
        assert_eq!(go(KeyCode::Char('l')), 1);
        assert_eq!(go(KeyCode::Down), 4);
        assert_eq!(go(KeyCode::Down), 4);
        assert_eq!(go(KeyCode::Char('k')), 1);
        assert_eq!(go(KeyCode::Right), 2);
        // Nothing below in the shorter row: its last card.
        assert_eq!(go(KeyCode::Char('j')), 4);
        assert_eq!(go(KeyCode::Right), 4);
        assert_eq!(go(KeyCode::Char('h')), 3);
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
        assert_eq!(a.focused(), Some(PaneId(1)));
    }

    #[test]
    fn overview_selection_follows_its_pane() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('o')));
        a.on_key(press(KeyCode::Right));
        assert_eq!(a.mode, Mode::Overview { selected: 1 });
        // Waiting agents go first, so pane 2 moves to the front.
        a.on_server(ServerMsg::PaneUpdated(info(2, AgentState::Waiting)));
        assert_eq!(a.mode, Mode::Overview { selected: 0 });
        a.on_server(ServerMsg::PaneAdded(info(3, AgentState::Waiting)));
        let selected = a.overview_order().iter().position(|&id| id == PaneId(2));
        assert_eq!(
            a.mode,
            Mode::Overview {
                selected: selected.unwrap()
            }
        );
    }

    /// The overview of one agent in `state`, with `r` pressed on it.
    fn replying(state: AgentState, activity: Option<ActivityKind>) -> App {
        let mut i = info(1, state);
        i.command = vec!["claude".into()];
        i.activity = activity.map(|kind| Activity {
            kind,
            text: "run rm".into(),
        });
        let mut a = app(vec![i]);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('o')));
        a.on_key(press(KeyCode::Char('r')));
        a
    }

    fn reply_kind(a: &App) -> Option<ReplyKind> {
        a.reply.as_ref().map(|r| r.kind)
    }

    #[test]
    fn reply_opens_edits_and_cancels() {
        let mut a = replying(AgentState::Waiting, Some(ActivityKind::TurnDone));
        assert_eq!(reply_kind(&a), Some(ReplyKind::Text));
        type_text(&mut a, "qoj");
        a.on_key(press(KeyCode::Backspace));
        a.on_paste("a\r\nb".into());
        assert_eq!(a.input, "qoa b");
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.reply, None);
        assert_eq!(a.mode, Mode::Overview { selected: 0 });

        let mut a = replying(AgentState::Waiting, Some(ActivityKind::Permission));
        assert_eq!(reply_kind(&a), Some(ReplyKind::Keys));
        a.on_paste("yes".into());
        type_text(&mut a, "x");
        assert!(a.input.is_empty());
    }

    #[test]
    fn reply_to_a_working_agent_is_queued() {
        let mut a = replying(AgentState::Working, None);
        assert_eq!(reply_kind(&a), Some(ReplyKind::Queue));
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        type_text(&mut a, "go");
        a.on_paste(" on\n".into());
        // The turn ending meanwhile doesn't hold it back.
        a.panes[0].info.state_since += 1;
        let actions = a.on_key(press(KeyCode::Enter));
        let queue = ClientMsg::Queue {
            pane: PaneId(1),
            text: "go on ".into(),
        };
        assert_eq!(actions, vec![Action::Send(queue)]);
        assert_eq!(a.reply, None);
        assert_eq!(a.flash(), Some("queued for p1"));
    }

    #[test]
    fn reply_box_and_clearing_come_from_the_queue_commands() {
        let mut i = info(1, AgentState::Idle);
        i.command = vec!["claude".into()];
        let mut a = app(vec![i]);
        let offered = |a: &App| {
            a.palette_lines()
                .contains(&PaletteLine::Row(PaletteRow::Command(Command::ClearQueue)))
        };
        assert!(!offered(&a));
        a.on_key(prefix());
        assert!(a.on_key(press(KeyCode::Char('E'))).is_empty());
        assert_eq!(a.flash(), Some("nothing is queued"));

        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('e')));
        assert_eq!(a.mode, Mode::Overview { selected: 0 });
        assert_eq!(reply_kind(&a), Some(ReplyKind::Queue));
        a.on_key(press(KeyCode::Esc));
        a.on_key(press(KeyCode::Esc));

        a.panes[0].info.queued = vec!["next".into()];
        assert!(offered(&a));
        a.on_key(prefix());
        let clear = ClientMsg::ClearQueue { pane: PaneId(1) };
        assert_eq!(
            a.on_key(press(KeyCode::Char('E'))),
            vec![Action::Send(clear)]
        );

        a.panes[0].info.command = vec!["/bin/zsh".into()];
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('e')));
        assert_eq!(a.reply, None);
        assert_eq!(a.flash(), Some("can't queue: it is a shell"));
    }

    #[test]
    fn reply_is_refused_where_it_cannot_be_given() {
        let a = replying(AgentState::Exited { code: Some(0) }, None);
        assert_eq!(a.reply, None);
        assert!(a.flash().is_some_and(|f| f.starts_with("can't reply")));
        let mut a = replying(AgentState::Waiting, Some(ActivityKind::Permission));
        a.on_key(press(KeyCode::Esc));
        a.overview_cols = 0;
        a.on_key(press(KeyCode::Char('r')));
        assert_eq!(a.reply, None);

        a.panes[0].info.command = vec!["/bin/zsh".into()];
        a.panes[0].info.activity = None;
        a.on_key(press(KeyCode::Char('r')));
        assert_eq!(a.flash(), Some("can't reply: it is a shell"));
    }

    #[test]
    fn reply_holds_the_mouse_and_goes_with_its_pane() {
        let mut a = replying(AgentState::Idle, None);
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        a.on_mouse(click, Some(Target::OverviewOutside));
        assert_eq!(a.mode, Mode::Overview { selected: 0 });
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.reply, None);
        assert_eq!(a.flash(), Some("p1 is gone, reply dropped"));
    }

    fn input_to(pane: u32, data: &[u8]) -> Action {
        Action::Send(ClientMsg::Input {
            pane: PaneId(pane),
            data: data.to_vec(),
        })
    }

    fn update_first(a: &mut App, change: impl FnOnce(&mut PaneInfo)) {
        let mut info = a.panes[0].info.clone();
        change(&mut info);
        a.on_server(ServerMsg::PaneUpdated(info));
    }

    #[test]
    fn reply_keys_are_sent_as_they_are() {
        for (key, data) in [('1', b"1"), ('2', b"2"), ('3', b"3"), ('d', b"\x1b")] {
            let mut a = replying(AgentState::Waiting, Some(ActivityKind::Permission));
            assert!(a.on_key(press(KeyCode::Enter)).is_empty());
            assert!(a.on_key(press(KeyCode::Char('4'))).is_empty());
            assert_eq!(a.on_key(press(KeyCode::Char(key))), vec![input_to(1, data)]);
            assert_eq!(a.reply, None);
        }
    }

    #[test]
    fn reply_to_a_stale_prompt_sends_nothing() {
        let changes: [fn(&mut PaneInfo); 3] = [
            |i| i.state = AgentState::Idle,
            |i| i.state_since += 1,
            |i| i.activity = None,
        ];
        for change in changes {
            let mut a = replying(AgentState::Waiting, Some(ActivityKind::Permission));
            update_first(&mut a, change);
            assert!(a.on_key(press(KeyCode::Char('1'))).is_empty());
            assert_eq!(a.reply, None);
            assert_eq!(a.flash(), Some("p1 has moved on, check again"));
        }
    }

    #[test]
    fn reply_to_a_stale_text_sends_on_the_second_enter() {
        let mut a = replying(AgentState::Idle, None);
        a.on_server(ServerMsg::Snapshot {
            pane: PaneId(1),
            seq: 0,
            size: Size { rows: 3, cols: 40 },
            data: b"\x1b[?2004h".to_vec(),
        });
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        type_text(&mut a, "go");
        update_first(&mut a, |i| i.state_since += 1);
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(a.input, "go");
        assert_eq!(a.flash(), Some("p1 has moved on, check again"));
        assert_eq!(
            a.on_key(press(KeyCode::Enter)),
            vec![input_to(1, b"\x1b[200~go\x1b[201~")]
        );
        assert_eq!(a.reply, None);
        std::thread::sleep(ENTER_DELAY);
        a.tick();
        assert_eq!(a.take_actions(), vec![input_to(1, b"\r")]);
    }

    #[test]
    fn reply_moves_on_to_the_next_waiting_agent() {
        let waiting = |id, since| {
            let mut i = info(id, AgentState::Waiting);
            i.command = vec!["claude".into()];
            i.state_since = since;
            i.activity = Some(Activity {
                kind: ActivityKind::Permission,
                text: String::new(),
            });
            i
        };
        let mut a = app(vec![
            waiting(1, 100),
            waiting(2, 200),
            info(3, AgentState::Idle),
        ]);
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('o')));
        a.on_key(press(KeyCode::Left));
        a.on_key(press(KeyCode::Char('r')));
        a.on_key(press(KeyCode::Char('1')));
        assert_eq!(a.mode, Mode::Overview { selected: 1 });
        update_first(&mut a, |i| i.state = AgentState::Idle);
        let selected = a.overview_order()[0];
        assert_eq!(selected, PaneId(2));
        assert_eq!(a.mode, Mode::Overview { selected: 0 });
        // Nobody else is waiting: the selection stays.
        a.on_key(press(KeyCode::Char('r')));
        a.on_key(press(KeyCode::Char('1')));
        assert_eq!(a.mode, Mode::Overview { selected: 0 });
    }

    #[test]
    fn spawned_pane_gets_focus_even_if_reply_comes_first() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.on_server(ServerMsg::Spawned { pane: PaneId(2) });
        assert_eq!(a.focused(), Some(PaneId(1)));
        a.on_server(ServerMsg::PaneAdded(info(2, AgentState::Starting)));
        assert_eq!(a.focused(), Some(PaneId(2)));
    }

    #[test]
    fn removal_moves_focus_and_resync_replaces_panes() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.focused(), Some(PaneId(2)));
        a.on_server(ServerMsg::Panes(vec![info(3, AgentState::Idle)]));
        let ids: Vec<u32> = a.panes.iter().map(|p| p.info.id.0).collect();
        assert_eq!(ids, vec![3]);
        assert_eq!(a.focused(), Some(PaneId(3)));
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

    fn pulse(a: &App, id: u32) -> Option<PulseKind> {
        let entry = a.panes.iter().find(|p| p.info.id == PaneId(id)).unwrap();
        entry.pulse_amount(a.frame).map(|(kind, _)| kind)
    }

    #[test]
    fn waiting_pulses() {
        let mut a = app(vec![info(1, AgentState::Working)]);
        update(&mut a, 1, AgentState::Waiting);
        assert_eq!(pulse(&a, 1), Some(PulseKind::Waiting));
    }

    #[test]
    fn idle_from_working_pulses_ok() {
        let mut a = app(vec![info(1, AgentState::Working)]);
        update(&mut a, 1, AgentState::Idle);
        assert_eq!(pulse(&a, 1), Some(PulseKind::Done));

        let mut a = app(vec![info(1, AgentState::Waiting)]);
        update(&mut a, 1, AgentState::Idle);
        assert_eq!(pulse(&a, 1), None);
    }

    #[test]
    fn exit_code_1_pulses_error() {
        let mut a = app(vec![info(1, AgentState::Working)]);
        update(&mut a, 1, AgentState::Exited { code: Some(1) });
        assert_eq!(pulse(&a, 1), Some(PulseKind::Failed));
    }

    #[test]
    fn upsert_doesnt_pulse() {
        let mut a = app(vec![info(1, AgentState::Working)]);
        a.on_server(ServerMsg::PaneAdded(info(2, AgentState::Waiting)));
        a.on_server(ServerMsg::Panes(vec![
            info(1, AgentState::Waiting),
            info(2, AgentState::Waiting),
        ]));
        assert!(a.panes.iter().all(|p| p.pulse.is_none()));
    }

    #[test]
    fn animations_off_doesnt_pulse() {
        let mut a = app(vec![info(1, AgentState::Working)]);
        a.animations = false;
        update(&mut a, 1, AgentState::Waiting);
        assert_eq!(pulse(&a, 1), None);
    }

    #[test]
    fn the_pulse_expires_after_12_ticks() {
        let mut a = app(vec![info(1, AgentState::Working)]);
        update(&mut a, 1, AgentState::Waiting);
        for _ in 1..PULSE_FRAMES {
            a.tick();
            assert_eq!(pulse(&a, 1), Some(PulseKind::Waiting));
        }
        a.tick();
        assert_eq!(pulse(&a, 1), None);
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
        assert_eq!(a.toasts.iter().next().unwrap().text, "p2 is waiting");
    }

    #[test]
    fn waiting_toast_names_the_pane() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Working),
        ]);
        update(&mut a, 2, AgentState::Waiting);
        let t = a.toasts.iter().next().unwrap();
        assert_eq!(t.kind, ToastKind::Waiting);
        assert_eq!(t.pane, Some(PaneId(2)));
        assert_eq!(t.text, "p2 is waiting");
    }

    #[test]
    fn exit_of_unfocused_pane_toasts() {
        for (code, kind, text) in [
            (Some(0), ToastKind::Done, "p2 finished"),
            (None, ToastKind::Done, "p2 finished"),
            (Some(3), ToastKind::Failed, "p2 failed (exit 3)"),
        ] {
            let mut a = app(vec![
                info(1, AgentState::Idle),
                info(2, AgentState::Working),
            ]);
            assert!(update(&mut a, 2, AgentState::Exited { code }).is_empty());
            let t = a.toasts.iter().next().unwrap();
            assert_eq!(
                (t.kind, t.pane, t.text.as_str()),
                (kind, Some(PaneId(2)), text)
            );
            // Only the change into the state is announced.
            a.toasts = Toasts::default();
            update(&mut a, 2, AgentState::Exited { code });
            assert!(a.toasts.iter().next().is_none());
        }
        let mut a = app(vec![info(1, AgentState::Working)]);
        update(&mut a, 1, AgentState::Exited { code: Some(0) });
        assert!(a.toasts.iter().next().is_none());
    }

    fn failing_pr(id: u32, state: AgentState) -> PaneInfo {
        PaneInfo {
            pr: Some(PullRequest {
                number: 7,
                url: "https://github.com/o/r/pull/7".into(),
                branch: "work".into(),
            }),
            pr_status: Some(PrStatus {
                state: PrState::Open,
                checks: PrChecks::Failing,
                changes_requested: false,
                approved: false,
            }),
            ..info(id, state)
        }
    }

    #[test]
    fn attention_covers_pr_trouble_after_waiting_agents() {
        let mut permission = info(4, AgentState::Waiting);
        permission.state_since = 9;
        permission.activity = Some(octo_protocol::Activity {
            kind: ActivityKind::Permission,
            text: "Allow Bash".into(),
        });
        let a = app(vec![
            failing_pr(1, AgentState::Idle),
            failing_pr(2, AgentState::Working),
            info(3, AgentState::Waiting),
            permission,
        ]);
        assert_eq!(a.overview_order(), [4, 3, 1, 2].map(PaneId));
        assert_eq!(a.waiting_count(), 3);
        assert_eq!(a.waiting_in(WorkspaceId(1)), 3);
    }

    #[test]
    fn state_counts_count_every_agent_once() {
        let a = app(vec![
            info(1, AgentState::Starting),
            info(2, AgentState::Working),
            info(3, AgentState::Waiting),
            info(4, AgentState::Idle),
            in_ws(5, 2, AgentState::Exited { code: Some(0) }),
            failing_pr(6, AgentState::Idle),
        ]);
        let c = a.state_counts();
        assert_eq!(
            c,
            StateCounts {
                waiting: 2,
                working: 2,
                idle: 1,
                exited: 1,
            }
        );
        assert_eq!(c.waiting, a.waiting_count());
        assert_eq!(c.waiting + c.working + c.idle + c.exited, a.panes.len());
    }

    #[test]
    fn new_pr_trouble_asks_for_attention_once() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Waiting),
        ]);
        a.on_server(ServerMsg::PaneUpdated(failing_pr(2, AgentState::Waiting)));
        assert_eq!(
            a.take_actions(),
            vec![Action::Notify {
                title: "octo".into(),
                body: "p2: CI failed on PR #7".into(),
            }]
        );
        a.on_server(ServerMsg::PaneUpdated(failing_pr(2, AgentState::Waiting)));
        assert!(a.take_actions().is_empty());
    }

    fn feedback(pane: u32, log: &str) -> ServerMsg {
        ServerMsg::PrFeedback {
            pane: PaneId(pane),
            feedback: PrFeedback {
                failures: vec![CheckFailure {
                    name: "test".into(),
                    url: "https://ci/1".into(),
                    log: Some(log.into()),
                }],
                reviews: Vec::new(),
            },
        }
    }

    /// An app whose only pane has a failing pull request and takes pastes.
    fn pr_app() -> App {
        let mut a = app(vec![failing_pr(1, AgentState::Idle)]);
        a.on_server(ServerMsg::Output {
            pane: PaneId(1),
            seq: 1,
            data: b"\x1b[?2004h".to_vec(),
        });
        a
    }

    fn follow_up(a: &mut App) -> Vec<Action> {
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('f')))
    }

    #[test]
    fn pr_follow_up_previews_and_sends_exactly_the_text() {
        let mut a = pr_app();
        assert_eq!(
            follow_up(&mut a),
            vec![Action::Send(ClientMsg::PrFeedback { pane: PaneId(1) })]
        );
        a.on_server(feedback(1, "boom\x1b[201~evil"));
        assert_eq!(a.mode, Mode::PrPreview);
        let text = a.pr_preview.as_ref().unwrap().text.clone();
        assert!(text.contains("> boom[201~evil"), "{text}");
        assert!(a.on_paste("typed".into()).is_empty());
        let data = format!("\x1b[200~{text}\x1b[201~").into_bytes();
        assert_eq!(
            a.on_key(press(KeyCode::Enter)),
            vec![Action::Send(ClientMsg::Input {
                pane: PaneId(1),
                data
            })]
        );
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.pr_preview.is_none());
    }

    #[test]
    fn pr_preview_stays_open_on_a_refusal_and_closes_on_esc() {
        // No bracketed paste.
        let mut a = app(vec![failing_pr(1, AgentState::Idle)]);
        a.on_server(feedback(1, "boom"));
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(a.mode, Mode::PrPreview);
        assert!(a.flash().unwrap().starts_with("can't send"));
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.pr_preview.is_none());
    }

    #[test]
    fn pr_preview_scrolls_within_the_text() {
        let mut a = pr_app();
        a.preview_size = (80, 5);
        a.on_server(feedback(1, &"line\n".repeat(20)));
        let scroll = |a: &App| a.pr_preview.as_ref().unwrap().scroll;
        a.on_key(press(KeyCode::Char('k')));
        assert_eq!(scroll(&a), 0);
        a.on_key(press(KeyCode::Char('G')));
        let last = scroll(&a);
        assert!(last > 0);
        a.on_key(press(KeyCode::Char('j')));
        assert_eq!(scroll(&a), last);
        a.on_key(press(KeyCode::Char('g')));
        assert_eq!(scroll(&a), 0);
    }

    fn caught_up(pane: u32, message: &str) -> ServerMsg {
        ServerMsg::CatchUp {
            pane: PaneId(pane),
            catch_up: CatchUp {
                prompt: Some("fix it".into()),
                message: Some(message.into()),
                ..CatchUp::default()
            },
        }
    }

    #[test]
    fn catch_up_is_asked_for_shown_and_closed() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.on_key(prefix());
        assert_eq!(
            a.on_key(press(KeyCode::Char('b'))),
            vec![Action::Send(ClientMsg::CatchUp { pane: PaneId(1) })]
        );
        for close in [KeyCode::Esc, KeyCode::Enter, KeyCode::Char('q')] {
            a.on_server(caught_up(1, "done"));
            assert_eq!(a.mode, Mode::CatchUp);
            assert!(a.on_paste("typed".into()).is_empty());
            assert!(a.on_key(press(close)).is_empty());
            assert_eq!(a.mode, Mode::Normal);
            assert!(a.catch_up.is_none());
        }
    }

    #[test]
    fn catch_up_reply_is_dropped_after_moving_on() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.on_server(caught_up(2, "done"));
        assert_eq!(a.mode, Mode::Normal);
        a.on_key(prefix());
        a.on_server(caught_up(1, "done"));
        assert!(a.catch_up.is_none());
    }

    #[test]
    fn catch_up_scrolls_within_the_text_and_closes_with_its_pane() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.preview_size = (80, 5);
        a.on_server(caught_up(1, &"line\n".repeat(20)));
        let scroll = |a: &App| a.catch_up.as_ref().unwrap().scroll;
        a.on_key(press(KeyCode::Char('k')));
        assert_eq!(scroll(&a), 0);
        a.on_key(press(KeyCode::Char('G')));
        let last = scroll(&a);
        assert!(last > 0);
        a.on_key(press(KeyCode::Char('j')));
        assert_eq!(scroll(&a), last);
        a.on_key(press(KeyCode::Char('g')));
        assert_eq!(scroll(&a), 0);
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.catch_up.is_none());
    }

    #[test]
    fn pr_reply_is_dropped_after_moving_on_and_empty_feedback_flashes() {
        let mut a = app(vec![
            failing_pr(1, AgentState::Idle),
            info(2, AgentState::Idle),
        ]);
        a.on_server(feedback(2, "boom"));
        assert_eq!(a.mode, Mode::Normal);
        a.on_server(ServerMsg::PrFeedback {
            pane: PaneId(1),
            feedback: PrFeedback {
                failures: Vec::new(),
                reviews: Vec::new(),
            },
        });
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.flash().unwrap().contains("no failed check"));
    }

    #[test]
    fn pr_follow_up_without_trouble_says_where_it_stands() {
        let mut pane = failing_pr(1, AgentState::Idle);
        pane.pr_status.as_mut().unwrap().checks = PrChecks::Pending;
        let mut a = app(vec![pane]);
        assert!(follow_up(&mut a).is_empty());
        assert_eq!(a.flash(), Some("PR #7: checks pending"));

        let mut a = app(vec![info(1, AgentState::Idle)]);
        assert!(follow_up(&mut a).is_empty());
        assert_eq!(a.flash(), Some("this agent has no pull request"));
    }

    #[test]
    fn pr_merged_offers_clean_up_after_a_y() {
        let mut pane = failing_pr(1, AgentState::Idle);
        pane.pr_status.as_mut().unwrap().state = PrState::Merged;
        let mut a = app(vec![pane]);
        assert!(follow_up(&mut a).is_empty());
        assert_eq!(a.mode, Mode::Confirm(Pending::CleanUpPr(PaneId(1))));
        assert!(a.on_key(press(KeyCode::Esc)).is_empty());
        assert_eq!(a.mode, Mode::Normal);
        follow_up(&mut a);
        assert_eq!(
            a.on_key(press(KeyCode::Char('y'))),
            vec![Action::Send(ClientMsg::CleanUpPr { pane: PaneId(1) })]
        );
    }

    #[test]
    fn pr_not_merged_offers_no_clean_up() {
        for (state, checks) in [
            (PrState::Closed, PrChecks::Failing),
            (PrState::Open, PrChecks::Pending),
            (PrState::Open, PrChecks::Passing),
        ] {
            let mut pane = failing_pr(1, AgentState::Idle);
            let status = pane.pr_status.as_mut().unwrap();
            (status.state, status.checks) = (state, checks);
            let mut a = app(vec![pane]);
            assert!(follow_up(&mut a).is_empty());
            assert_eq!(a.mode, Mode::Normal);
            assert!(a.flash().unwrap().starts_with("PR #7: "));
        }
        let mut pane = failing_pr(1, AgentState::Idle);
        pane.pr_status = None;
        let mut a = app(vec![pane]);
        follow_up(&mut a);
        assert_eq!(a.flash(), Some("PR #7: status not known yet"));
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
    fn zoom_shows_only_the_focused_tile() {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Idle),
            info(3, AgentState::Idle),
        ]);
        a.splits
            .as_mut()
            .unwrap()
            .split(PaneId(1), Dir::Right, PaneId(2));
        a.show(PaneId(2));
        let main = ratatui::layout::Rect::new(0, 0, 100, 30);
        let ids = |a: &App| {
            crate::view::tile_areas(a, main)
                .iter()
                .map(|t| t.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&a), vec![PaneId(1), PaneId(2)]);
        command(&mut a, 'z');
        assert!(a.zoomed);
        assert_eq!(ids(&a), vec![PaneId(2)]);
        command(&mut a, 'z');
        assert_eq!(ids(&a).len(), 2);
    }

    #[test]
    fn small_screens_show_only_the_focused_tile() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.splits
            .as_mut()
            .unwrap()
            .split(PaneId(1), Dir::Right, PaneId(2));
        a.show(PaneId(2));
        let tiles = crate::view::tile_areas(&a, ratatui::layout::Rect::new(0, 0, 30, 10));
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].0, PaneId(2));
        // The tree is kept for when there is room.
        assert_eq!(a.splits.as_ref().unwrap().leaves().len(), 2);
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

    fn type_search(a: &mut App, text: &str) {
        a.on_key(press(KeyCode::Char('/')));
        for c in text.chars() {
            assert!(a.on_key(press(KeyCode::Char(c))).is_empty());
        }
    }

    /// The current match and the count.
    type Found = (Option<(u16, u16)>, Option<(usize, usize)>);

    fn found(a: &App) -> Found {
        let search = a.search.as_ref().unwrap();
        (search.current, search.count)
    }

    #[test]
    fn search_jumps_to_the_nearest_match_as_you_type() {
        let mut a = scrolling();
        a.on_scroll(2);
        type_search(&mut a, "");
        assert_eq!(found(&a), (None, None));

        // Above the view: centered.
        a.on_key(press(KeyCode::Char('2')));
        assert_eq!(offset(&a), 7);
        assert_eq!(found(&a), (Some((1, 0)), Some((1, 1))));

        // No match returns to where the search started.
        a.on_key(press(KeyCode::Char('x')));
        assert_eq!(offset(&a), 2);
        assert_eq!(found(&a), (None, Some((0, 0))));

        // A visible match doesn't move the view.
        a.on_key(press(KeyCode::Backspace));
        a.on_key(press(KeyCode::Backspace));
        a.on_key(press(KeyCode::Char('7')));
        assert_eq!(offset(&a), 2);
        assert_eq!(found(&a), (Some((1, 0)), Some((1, 1))));
    }

    #[test]
    fn search_wraps_around_to_the_newest_match() {
        let mut a = scrolling();
        a.on_scroll(7);
        type_search(&mut a, "10");
        assert_eq!(offset(&a), 0);
        assert_eq!(found(&a), (Some((2, 0)), Some((1, 1))));
    }

    #[test]
    fn search_enter_keeps_it_and_esc_drops_it() {
        let mut a = scrolling();
        type_search(&mut a, "");
        a.on_key(press(KeyCode::Enter));
        assert!(a.search.is_none());

        type_search(&mut a, "q");
        a.on_key(press(KeyCode::Enter));
        assert!(!a.search.as_ref().unwrap().typing);
        assert_eq!(a.mode, Mode::Scroll);

        a.on_scroll(1);
        type_search(&mut a, "2");
        assert_eq!(offset(&a), 7);
        a.on_key(press(KeyCode::Esc));
        assert!(a.search.is_none());
        assert_eq!(offset(&a), 1);
        assert_eq!(a.mode, Mode::Scroll);
    }

    #[test]
    fn search_takes_a_paste_as_one_line_and_ends_with_scroll_mode() {
        let mut a = scrolling();
        type_search(&mut a, "");
        assert!(a.on_paste("a\r\nb\t".into()).is_empty());
        assert_eq!(a.search.as_ref().unwrap().text, "a b");
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.search.is_none());
    }

    #[test]
    fn search_n_goes_older_and_shift_n_newer_wrapping() {
        let mut a = scrolling();
        // "1" is on the oldest line and on the newest, "10".
        type_search(&mut a, "1");
        a.on_key(press(KeyCode::Enter));
        assert_eq!(found(&a), (Some((2, 0)), Some((1, 2))));
        for (key, expected, current, count) in [
            ('n', 7, (0, 0), (2, 2)),
            ('n', 0, (2, 0), (1, 2)),
            ('N', 7, (0, 0), (2, 2)),
            ('N', 0, (2, 0), (1, 2)),
        ] {
            a.on_key(press(KeyCode::Char(key)));
            assert_eq!(offset(&a), expected, "{key}");
            assert_eq!(found(&a), (Some(current), Some(count)), "{key}");
        }
    }

    #[test]
    fn search_forgets_the_match_when_the_view_moves() {
        let mut a = scrolling();
        type_search(&mut a, "1");
        a.on_key(press(KeyCode::Enter));
        for code in [KeyCode::Up, KeyCode::PageUp, KeyCode::Char('g')] {
            a.on_key(press(KeyCode::Char('n')));
            a.on_key(press(code));
            assert_eq!(found(&a), (None, None), "{code:?}");
        }
        // At the oldest line: `n` goes on from the view.
        a.on_key(press(KeyCode::Char('n')));
        assert_eq!(offset(&a), 7);
        assert_eq!(found(&a), (Some((0, 0)), Some((2, 2))));

        a.on_server(ServerMsg::Snapshot {
            pane: PaneId(1),
            seq: 2,
            size: Size { rows: 3, cols: 10 },
            data: b"1".to_vec(),
        });
        assert_eq!(found(&a), (None, None));
        assert!(a.search.as_ref().unwrap().query.is_some());

        // Esc drops the search first, then leaves scroll mode.
        a.on_key(press(KeyCode::Esc));
        assert!(a.search.is_none());
        assert_eq!(a.mode, Mode::Scroll);
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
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
        a.show(PaneId(1));
        a
    }

    #[test]
    fn mouse_click_focuses_other_pane_and_header_toggles_zoom() {
        let mut a = two();
        a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
        assert_eq!(a.focused(), Some(PaneId(2)));
        a.on_mouse(click(), Some(Target::Header(PaneId(1))));
        assert_eq!(a.focused(), Some(PaneId(1)));
        assert!(!a.zoomed);
        a.on_mouse(click(), Some(Target::Header(PaneId(1))));
        assert!(a.zoomed);
    }

    /// Left-clicks the top-right corner of the screen, where the newest toast is.
    fn click_toast(a: &mut App) {
        let screen = ratatui::layout::Rect::new(0, 0, 120, 40);
        let target = crate::view::hit(a, screen, 119, 0);
        assert_eq!(target, Some(Target::Toast(0)));
        a.on_mouse(click(), target);
    }

    #[test]
    fn click_on_toast_focuses_its_pane() {
        let mut a = two();
        a.toasts.push(Toast {
            text: "p2 is waiting".into(),
            kind: ToastKind::Waiting,
            pane: Some(PaneId(2)),
            born: Instant::now(),
        });
        click_toast(&mut a);
        assert_eq!(a.focused(), Some(PaneId(2)));
        assert!(a.toasts.iter().next().is_none());
        assert!(a.selection.is_none());
    }

    #[test]
    fn click_on_info_toast_dismisses_it() {
        let mut a = two();
        a.set_flash("copied");
        click_toast(&mut a);
        assert_eq!(a.focused(), Some(PaneId(1)));
        assert!(a.toasts.iter().next().is_none());
        assert!(a.selection.is_none());
    }

    #[test]
    fn mouse_click_leaves_scroll_mode_on_focus_change() {
        let mut a = scrolling();
        a.on_scroll(3);
        let id = a.panes[0].info.id;
        let other = PaneId(id.0 + 100);
        a.panes.push(PaneEntry::new(
            info(other.0, AgentState::Idle),
            Size { rows: 3, cols: 40 },
        ));
        let actions = a.on_mouse(
            click(),
            Some(Target::Term {
                pane: other,
                col: 0,
                row: 0,
            }),
        );
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused(), Some(other));
        assert_eq!(actions, vec![Action::SetMouseCapture(false)]);
    }

    #[test]
    fn mouse_overview_rows_and_outside() {
        let mut a = two();
        a.mode = Mode::Overview { selected: 0 };
        a.on_mouse(click(), Some(Target::OverviewRow(1)));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused(), Some(PaneId(2)));
        a.mode = Mode::Overview { selected: 0 };
        a.on_mouse(click(), Some(Target::OverviewOutside));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused(), Some(PaneId(2)));
    }

    fn release() -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            ..click()
        }
    }

    /// Presses and releases on the bar entry of workspace `id`.
    fn click_workspace(a: &mut App, id: u32) {
        let target = Some(Target::Workspace(WorkspaceId(id)));
        a.on_mouse(click(), target);
        a.on_mouse(release(), target);
    }

    /// Presses on workspace `from`, drags through `path` and releases on its
    /// last step.
    fn drag_workspace(a: &mut App, from: u32, path: &[Option<u32>]) -> Vec<Action> {
        let entry = |id: u32| Target::Workspace(WorkspaceId(id));
        let drag = MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            ..click()
        };
        let mut actions = a.on_mouse(click(), Some(entry(from)));
        for step in path {
            actions.extend(a.on_mouse(drag, step.map(entry)));
        }
        let last = path.last().copied().flatten();
        actions.extend(a.on_mouse(release(), last.map(entry)));
        actions
    }

    #[test]
    fn workspace_drag_moves_it() {
        let moved = |workspace, to| {
            vec![Action::Send(ClientMsg::MoveWorkspace {
                workspace: WorkspaceId(workspace),
                to: WorkspaceId(to),
            })]
        };
        let mut a = two_workspaces();
        assert_eq!(drag_workspace(&mut a, 1, &[Some(2)]), moved(1, 2));
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.workspace_drag.is_none());
        // Dragging another one switches to it at the press.
        assert_eq!(drag_workspace(&mut a, 2, &[Some(1)]), moved(2, 1));
        assert_eq!(a.current, WorkspaceId(2));
    }

    #[test]
    fn workspace_drag_outside_cancels() {
        let mut a = two_workspaces();
        assert!(drag_workspace(&mut a, 1, &[Some(2), None]).is_empty());
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.workspace_drag.is_none());
    }

    #[test]
    fn workspace_drag_and_back_opens_no_menu() {
        let mut a = two_workspaces();
        assert!(drag_workspace(&mut a, 1, &[None, Some(1)]).is_empty());
        assert_eq!(a.mode, Mode::Normal);
        // Moving within the entry is still a click.
        drag_workspace(&mut a, 1, &[Some(1)]);
        assert!(matches!(a.mode, Mode::Menu { .. }));
    }

    #[test]
    fn click_other_workspace_opens_no_menu() {
        let mut a = two_workspaces();
        click_workspace(&mut a, 2);
        assert_eq!(a.current, WorkspaceId(2));
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn click_current_workspace_opens_menu() {
        let mut a = two_workspaces();
        // Another workspace still switches.
        a.on_mouse(click(), Some(Target::Workspace(WorkspaceId(2))));
        assert_eq!(a.current, WorkspaceId(2));
        assert_eq!(a.mode, Mode::Normal);
        a.on_mouse(release(), Some(Target::Workspace(WorkspaceId(2))));
        assert_eq!(a.mode, Mode::Normal);
        // The current one opens the menu.
        click_workspace(&mut a, 2);
        assert_eq!(
            a.mode,
            Mode::Menu {
                on: MenuFor::Workspace(WorkspaceId(2)),
                selected: 0
            }
        );
        // A click outside closes it.
        a.on_mouse(click(), Some(Target::MenuOutside));
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn right_click_opens_the_menu_of_any_workspace() {
        let right = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            ..click()
        };
        let mut a = two_workspaces();
        a.on_mouse(right, Some(Target::Workspace(WorkspaceId(2))));
        assert_eq!(
            a.mode,
            Mode::Menu {
                on: MenuFor::Workspace(WorkspaceId(2)),
                selected: 0
            }
        );
        // It doesn't switch, and the menu acts on the clicked workspace.
        assert_eq!(a.current, WorkspaceId(1));
        a.on_mouse(click(), Some(Target::MenuItem(0)));
        assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(2))));
        assert_eq!(a.input, "two");
        // Other modes ignore it.
        a.on_mouse(right, Some(Target::Workspace(WorkspaceId(1))));
        assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(2))));
        a.on_key(press(KeyCode::Esc));
        // Outside the menu it closes it.
        a.on_mouse(right, Some(Target::Workspace(WorkspaceId(1))));
        a.on_mouse(right, Some(Target::MenuOutside));
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn right_click_opens_the_menu_of_an_agent() {
        let right = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: 5,
            row: 3,
            modifiers: KeyModifiers::NONE,
        };
        for target in [Target::Sidebar(PaneId(2)), Target::Header(PaneId(2))] {
            let mut a = two();
            a.on_mouse(right, Some(target));
            let on = MenuFor::Pane {
                pane: PaneId(2),
                col: 5,
                row: 3,
            };
            assert_eq!(a.mode, Mode::Menu { on, selected: 0 });
            // The focus stays; the menu acts on the clicked agent.
            assert_eq!(a.focused(), Some(PaneId(1)));
            a.on_mouse(click(), Some(Target::MenuItem(0)));
            assert_eq!(a.mode, Mode::Prompt(PromptFor::RenamePane(PaneId(2))));
            assert_eq!(a.input, "p2");
            a.on_key(press(KeyCode::Esc));

            // Closing asks first.
            a.on_mouse(right, Some(target));
            a.on_mouse(click(), Some(Target::MenuItem(2)));
            assert_eq!(a.mode, Mode::Confirm(Pending::ClosePane(PaneId(2))));
            assert_eq!(
                a.on_key(press(KeyCode::Char('y'))),
                vec![Action::Send(ClientMsg::Close { pane: PaneId(2) })]
            );
            a.on_mouse(right, Some(target));
            a.on_mouse(click(), Some(Target::MenuItem(2)));
            assert!(a.on_key(press(KeyCode::Char('n'))).is_empty());
            assert_eq!(a.mode, Mode::Normal);
        }
    }

    #[test]
    fn pin_key_and_menu_send_the_opposite_of_the_pin() {
        let on = MenuFor::Pane {
            pane: PaneId(1),
            col: 0,
            row: 0,
        };
        let mut a = two();
        assert_eq!(a.menu_items(on), ["Rename", "Pin", "Close"]);
        for pinned in [true, false] {
            let sent = [Action::Send(ClientMsg::PinPane {
                pane: PaneId(1),
                pinned,
            })];
            a.on_key(prefix());
            assert_eq!(a.on_key(press(KeyCode::Char('*'))), sent);
            a.open_menu(on);
            assert_eq!(a.on_key(press(KeyCode::Char('p'))), sent);
            assert_eq!(a.mode, Mode::Normal);
            a.open_menu(on);
            assert_eq!(a.on_mouse(click(), Some(Target::MenuItem(1))), sent);
            a.panes[0].info.pinned = true;
        }
        assert_eq!(a.menu_items(on), ["Rename", "Unpin", "Close"]);
    }

    #[test]
    fn pin_key_without_a_focused_pane_sends_nothing() {
        let mut a = app(Vec::new());
        a.on_key(prefix());
        assert_eq!(a.on_key(press(KeyCode::Char('*'))), []);
    }

    #[test]
    fn workspace_menu_has_no_pin() {
        let mut a = two_workspaces();
        let on = MenuFor::Workspace(WorkspaceId(2));
        assert_eq!(a.menu_items(on), ["Rename", "Close"]);
        a.open_menu(on);
        assert!(a.on_key(press(KeyCode::Char('p'))).is_empty());
        assert!(matches!(a.mode, Mode::Menu { .. }));
    }

    #[test]
    fn agent_menu_closes_when_its_agent_goes() {
        let right = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            ..click()
        };
        let mut a = two();
        a.on_mouse(right, Some(Target::Sidebar(PaneId(1))));
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
        assert!(matches!(a.mode, Mode::Menu { .. }));
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn workspace_menu_selection_follows_the_pointer() {
        let moved = MouseEvent {
            kind: MouseEventKind::Moved,
            ..click()
        };
        let at = |selected| Mode::Menu {
            on: MenuFor::Workspace(WorkspaceId(1)),
            selected,
        };
        let mut a = two_workspaces();
        click_workspace(&mut a, 1);
        a.on_mouse(moved, Some(Target::MenuItem(1)));
        assert_eq!(a.mode, at(1));
        // Leaving the menu keeps the last selection.
        a.on_mouse(moved, Some(Target::MenuOutside));
        assert_eq!(a.mode, at(1));
        a.on_mouse(moved, Some(Target::MenuItem(0)));
        assert_eq!(a.mode, at(0));
    }

    #[test]
    fn workspace_menu_rename_starts_from_the_name() {
        let mut a = two_workspaces();
        click_workspace(&mut a, 1);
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
        click_workspace(&mut a, 1);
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
        click_workspace(&mut a, 1);
        a.on_key(press(KeyCode::Down));
        a.on_key(press(KeyCode::Down));
        assert_eq!(
            a.mode,
            Mode::Menu {
                on: MenuFor::Workspace(WorkspaceId(1)),
                selected: 1
            }
        );
        a.on_key(press(KeyCode::Enter));
        assert_eq!(
            a.mode,
            Mode::Confirm(Pending::CloseWorkspace(WorkspaceId(1)))
        );
        a.on_key(press(KeyCode::Esc));
        click_workspace(&mut a, 1);
        a.on_key(press(KeyCode::Char('r')));
        assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(1))));
        a.on_key(press(KeyCode::Esc));
        click_workspace(&mut a, 1);
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn workspace_menu_closes_when_its_workspace_goes() {
        let mut a = two_workspaces();
        click_workspace(&mut a, 1);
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
        assert_eq!(a.focused(), Some(PaneId(1)));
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
        assert_eq!(a.focused(), Some(PaneId(2)));
    }

    #[test]
    fn only_a_press_counts_as_input() {
        let mut a = two_showing(b"\x1b[?1003h\x1b[?1006h");
        let mut send = |kind| match a.on_mouse(wheel(kind), term(1)).pop() {
            Some(Action::Send(msg)) => msg,
            other => panic!("{other:?}"),
        };
        for kind in [
            MouseEventKind::Moved,
            MouseEventKind::Up(MouseButton::Left),
            MouseEventKind::ScrollUp,
        ] {
            assert!(matches!(send(kind), ClientMsg::Pointer { .. }), "{kind:?}");
        }
        let press = send(MouseEventKind::Down(MouseButton::Left));
        assert!(matches!(press, ClientMsg::Input { .. }));
    }

    #[test]
    fn moving_the_focus_marks_finished_turns_seen() {
        let waiting = |id, kind| PaneInfo {
            activity: Some(Activity {
                kind,
                text: "x".into(),
            }),
            ..info(id, AgentState::Waiting)
        };
        let seen = |id| Action::Send(ClientMsg::Seen { pane: PaneId(id) });
        let mut a = app(vec![
            waiting(1, ActivityKind::TurnDone),
            waiting(2, ActivityKind::TurnDone),
            waiting(3, ActivityKind::Permission),
            info(4, AgentState::Waiting),
        ]);
        a.show(PaneId(1));
        let before = a.focused();
        assert!(a.seen_since(before).is_empty());
        a.show(PaneId(2));
        assert_eq!(a.seen_since(before), vec![seen(1), seen(2)]);
        // One that asks something, or might, keeps waiting.
        a.show(PaneId(3));
        assert!(a.seen_since(Some(PaneId(4))).is_empty());
    }

    #[test]
    fn mouse_wheel_without_history_stays_live() {
        let mut a = two_showing(b"hi");
        a.mouse = true;
        let up = wheel(MouseEventKind::ScrollUp);
        assert!(a.on_mouse(up, term(1)).is_empty());
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn mouse_wheel_reaches_an_unfocused_mouse_program() {
        let mut a = two_showing(b"\x1b[?1000h\x1b[?1006h");
        a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
        let up = wheel(MouseEventKind::ScrollUp);
        assert_eq!(
            a.on_mouse(up, term(1)),
            vec![Action::Send(ClientMsg::Pointer {
                pane: PaneId(1),
                data: b"\x1b[<64;3;2M".to_vec(),
            })]
        );
        assert_eq!(a.focused(), Some(PaneId(1)));
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn mouse_wheel_sends_arrows_to_a_full_screen_program() {
        for (data, arrow) in [
            (&b"\x1b[?1049h"[..], &b"\x1b[A"[..]),
            (b"\x1b[?1049h\x1b[?1h", b"\x1bOA"),
        ] {
            let mut a = two_showing(data);
            a.mouse = true;
            let up = wheel(MouseEventKind::ScrollUp);
            assert_eq!(
                a.on_mouse(up, term(1)),
                vec![Action::Send(ClientMsg::Pointer {
                    pane: PaneId(1),
                    data: arrow.repeat(3),
                })]
            );
            assert_eq!(a.mode, Mode::Normal);
        }
    }

    fn mouse_at(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            ..click()
        }
    }

    /// Feeds `data` to pane 1 of [`two`].
    fn two_showing(data: &[u8]) -> App {
        let mut a = two();
        a.on_server(ServerMsg::Snapshot {
            pane: PaneId(1),
            seq: 1,
            size: Size { rows: 3, cols: 10 },
            data: data.to_vec(),
        });
        a
    }

    /// Presses at the first cell of pane 1, whose terminal is at (30, 1),
    /// drags to (`column`, `row`) on screen and releases.
    fn select(a: &mut App, column: u16, row: u16) -> Vec<Action> {
        let target = Some(Target::Term {
            pane: PaneId(1),
            col: 0,
            row: 0,
        });
        let left = MouseButton::Left;
        a.on_mouse(mouse_at(MouseEventKind::Down(left), 30, 1), target);
        a.on_mouse(mouse_at(MouseEventKind::Drag(left), column, row), None);
        a.on_mouse(mouse_at(MouseEventKind::Up(left), column, row), None)
    }

    #[test]
    fn mouse_drag_copies() {
        let mut a = two_showing(b"hello\r\nworld");
        let actions = select(&mut a, 34, 2);
        assert_eq!(actions, vec![Action::Copy("hello\nworld".into())]);
        assert_eq!(a.flash(), Some("copied 2 lines"));
        assert!(a.selection.is_none());
    }

    #[test]
    fn mouse_plain_click_copies_nothing() {
        let mut a = two_showing(b"hello");
        a.on_mouse(
            mouse_at(MouseEventKind::Down(MouseButton::Left), 30, 1),
            term(1),
        );
        let actions = a.on_mouse(mouse_at(MouseEventKind::Up(MouseButton::Left), 30, 1), None);
        assert!(actions.is_empty());
        assert_eq!(a.flash(), None);
        assert!(a.selection.is_none());
    }

    /// Presses on agent `pane`, drags over `over` and releases there.
    fn drag_row(a: &mut App, pane: u32, over: Option<Target>) -> Vec<Action> {
        let left = MouseButton::Left;
        a.on_mouse(click(), Some(Target::Sidebar(PaneId(pane))));
        a.on_mouse(mouse_at(MouseEventKind::Drag(left), 0, 0), over);
        a.on_mouse(mouse_at(MouseEventKind::Up(left), 0, 0), over)
    }

    fn three() -> App {
        app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Idle),
            info(3, AgentState::Idle),
        ])
    }

    #[test]
    fn pinned_and_unpinned_panes_cannot_be_dragged_across() {
        let mut a = three();
        for i in [0, 1] {
            a.panes[i].info.pinned = true;
        }
        let over = |id| Some(Target::Sidebar(PaneId(id)));
        assert_eq!(drag_row(&mut a, 1, over(3)), []);
        assert_eq!(drag_row(&mut a, 3, over(1)), []);
        assert_eq!(
            drag_row(&mut a, 1, over(2)),
            [Action::Send(ClientMsg::MovePane {
                pane: PaneId(1),
                to: PaneId(2),
            })]
        );
    }

    #[test]
    fn sidebar_drag_moves_an_agent() {
        let mut a = three();
        let actions = drag_row(&mut a, 3, Some(Target::Sidebar(PaneId(1))));
        assert_eq!(
            actions,
            vec![Action::Send(ClientMsg::MovePane {
                pane: PaneId(3),
                to: PaneId(1)
            })]
        );
        assert_eq!(a.sidebar_drag, None);
        assert_eq!(a.focused(), Some(PaneId(3)));
    }

    #[test]
    fn sidebar_drag_plain_click_only_focuses() {
        let mut a = three();
        a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
        assert_eq!(a.focused(), Some(PaneId(2)));
        let up = mouse_at(MouseEventKind::Up(MouseButton::Left), 0, 0);
        let actions = a.on_mouse(up, Some(Target::Sidebar(PaneId(2))));
        assert!(actions.is_empty());
        assert_eq!(a.sidebar_drag, None);
    }

    #[test]
    fn sidebar_drag_outside_cancels() {
        let mut a = three();
        assert!(drag_row(&mut a, 2, None).is_empty());
        assert!(drag_row(&mut a, 2, Some(Target::Sidebar(PaneId(2)))).is_empty());
        assert_eq!(a.sidebar_drag, None);

        // The target closes before the release.
        let left = MouseButton::Left;
        let over = Some(Target::Sidebar(PaneId(3)));
        a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
        a.on_mouse(mouse_at(MouseEventKind::Drag(left), 0, 0), over);
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(3) });
        let up = mouse_at(MouseEventKind::Up(left), 0, 0);
        assert!(a.on_mouse(up, over).is_empty());
        assert_eq!(a.sidebar_drag, None);
    }

    #[test]
    fn sidebar_drag_is_off_in_attention_order() {
        let mut a = three();
        a.sidebar_order = SidebarOrder::Attention;
        assert!(drag_row(&mut a, 3, Some(Target::Sidebar(PaneId(1)))).is_empty());
        assert_eq!(a.sidebar_drag, None);
    }

    #[test]
    fn mouse_drag_over_the_sidebar_stays_in_the_pane() {
        let mut a = two_showing(b"hello\r\nworld");
        let actions = select(&mut a, 0, 2);
        assert_eq!(actions, vec![Action::Copy("hello\nw".into())]);
    }

    #[test]
    fn mouse_drag_goes_to_a_mouse_program_except_in_scroll_mode() {
        let mut a = two_showing(b"\x1b[?1002h\x1b[?1006hhello");
        let actions = select(&mut a, 34, 1);
        assert!(a.selection.is_none());
        assert!(!actions.iter().any(|a| matches!(a, Action::Copy(_))));

        a.mode = Mode::Scroll;
        let actions = select(&mut a, 34, 1);
        assert_eq!(actions, vec![Action::Copy("hello".into())]);
    }

    /// A selection in progress in pane 1 of [`two`].
    fn selecting() -> App {
        let mut a = two_showing(b"1\r\n2\r\n3\r\n4\r\n5");
        let left = MouseButton::Left;
        a.on_mouse(mouse_at(MouseEventKind::Down(left), 32, 1), term(1));
        a.on_mouse(mouse_at(MouseEventKind::Drag(left), 30, 1), None);
        assert!(a.selection.is_some());
        a
    }

    #[test]
    fn selection_scrolls_on_tick_while_past_the_edge() {
        let mut a = two_showing(b"1\r\n2\r\n3\r\n4\r\n5");
        let left = MouseButton::Left;
        // The pane's top is at row 1, so row 0 is past it.
        a.on_mouse(mouse_at(MouseEventKind::Down(left), 32, 2), term(1));
        a.on_mouse(mouse_at(MouseEventKind::Drag(left), 30, 0), None);
        let offset = |a: &App| a.selection.as_ref().map(|s| s.screen().scrollback());
        assert_eq!(offset(&a), Some(1));
        a.tick();
        assert_eq!(offset(&a), Some(2));
        assert_eq!(a.panes[0].mirror.scroll_offset(), 0);
    }

    #[test]
    fn selection_is_cancelled_by_keys_and_paste() {
        let mut a = selecting();
        assert!(a.on_key(press(KeyCode::Esc)).is_empty());
        assert!(a.selection.is_none());

        let mut a = selecting();
        assert!(!a.on_key(press(KeyCode::Char('x'))).is_empty());
        assert!(a.selection.is_none());

        let mut a = selecting();
        assert!(!a.on_paste("x".into()).is_empty());
        assert!(a.selection.is_none());
    }

    #[test]
    fn cursor_style_follows_the_focused_pane() {
        use vt100::CursorStyle;
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        a.focused = Some(PaneId(1));
        assert_eq!(a.cursor_style(), CursorStyle::Default);
        a.on_server(ServerMsg::Output {
            pane: PaneId(1),
            seq: 1,
            data: b"\x1b[2 q".to_vec(),
        });
        assert_eq!(a.cursor_style(), CursorStyle::SteadyBlock);
        a.focused = Some(PaneId(2));
        assert_eq!(a.cursor_style(), CursorStyle::Default);
        a.focused = None;
        assert_eq!(a.cursor_style(), CursorStyle::Default);
    }

    #[test]
    fn selection_is_cleared_by_focus_change_removal_and_resize() {
        let mut a = selecting();
        a.on_server(ServerMsg::Output {
            pane: PaneId(1),
            seq: 2,
            data: b"more".to_vec(),
        });
        assert!(a.selection.is_some());

        a.pending_focus = Some(PaneId(3));
        a.on_server(ServerMsg::PaneAdded(info(3, AgentState::Idle)));
        assert!(a.selection.is_none());

        let mut a = selecting();
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert!(a.selection.is_none());

        let mut a = selecting();
        a.set_sizes(
            Size::DEFAULT,
            vec![PaneSize {
                pane: PaneId(1),
                size: Size { rows: 9, cols: 9 },
            }],
        );
        assert!(a.selection.is_none());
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
        a.diff = Some(DiffView::new(PaneId(1), vec!["x".into(); 50], false));
        a.on_mouse(wheel(MouseEventKind::ScrollDown), Some(Target::Diff));
        // The cursor is taken along when it would scroll out of view.
        assert_eq!(a.diff.as_ref().map(|d| (d.cursor, d.offset)), Some((3, 3)));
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

    fn open_pr(title: Option<&str>) -> Action {
        Action::Send(ClientMsg::OpenPr {
            pane: PaneId(1),
            title: title.map(str::to_owned),
        })
    }

    #[test]
    fn pull_request_asks_for_a_title_first() {
        let mut a = with_worktree();
        assert!(command(&mut a, 'P').is_empty());
        assert_eq!(a.mode, Mode::Prompt(PromptFor::PullRequest(PaneId(1))));
        assert_eq!(a.input, a.panes[0].info.name);

        a.on_key(press(KeyCode::Char('!')));
        let title = format!("{}!", a.panes[0].info.name);
        assert_eq!(a.on_key(press(KeyCode::Enter)), vec![open_pr(Some(&title))]);
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.flash(), Some("pushing…"));
    }

    #[test]
    fn pull_request_without_a_title_sends_nothing() {
        let mut a = with_worktree();
        command(&mut a, 'P');
        a.input = "  ".into();
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.flash(), None);
    }

    #[test]
    fn pull_request_that_exists_is_pushed_to_at_once() {
        let mut a = with_worktree();
        a.panes[0].info.pr = Some(PullRequest {
            number: 7,
            url: "https://github.com/o/r/pull/7".into(),
            branch: "octo/p1".into(),
        });
        assert_eq!(command(&mut a, 'P'), vec![open_pr(None)]);
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.flash(), Some("pushing…"));
    }

    #[test]
    fn pull_request_prompt_closes_with_its_pane() {
        let mut a = with_worktree();
        command(&mut a, 'P');
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.mode, Mode::Normal);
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
            (KeyCode::Up, (0, 0)),
            (KeyCode::Char('j'), (1, 0)),
            (KeyCode::Down, (2, 0)),
            (KeyCode::Char('j'), (3, 1)),
            (KeyCode::Char('k'), (2, 1)),
            (KeyCode::PageDown, (5, 3)),
            (KeyCode::PageUp, (2, 2)),
            (KeyCode::Char('G'), (9, 7)),
            (KeyCode::PageDown, (9, 7)),
            (KeyCode::Char('g'), (0, 0)),
            (KeyCode::Char('z'), (0, 0)),
        ] {
            assert!(a.on_key(press(code)).is_empty(), "{code:?}");
            assert_eq!(
                a.diff.as_ref().map(|d| (d.cursor, d.offset)),
                Some(expected),
                "{code:?}"
            );
        }
        assert!(a.on_paste("text".into()).is_empty());
        a.on_key(press(KeyCode::Char('q')));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.diff, None);
    }

    const TWO_FILES: &str = "diff --git a/a b/a\n@@ -1 +1,2 @@\n one\n+two\n\
                             @@ -9 +10 @@\n nine\ndiff --git a/b b/b\n@@ -1 +1 @@\n-x\n+y\n";

    #[test]
    fn diff_jumps_between_files_and_keeps_a_range_in_its_hunk() {
        let mut a = with_worktree();
        command(&mut a, 'v');
        a.on_server(ServerMsg::Diff {
            pane: PaneId(1),
            text: TWO_FILES.into(),
            truncated: false,
        });
        let cursor = |a: &App| a.diff.as_ref().map(|d| d.cursor);
        let rows = |a: &App| a.diff.as_ref().map(DiffView::selected_rows);

        for (c, row) in [(']', 6), (']', 6), ('j', 7), ('[', 6), ('[', 0)] {
            a.on_key(press(KeyCode::Char(c)));
            assert_eq!(cursor(&a), Some(row), "{c}");
        }

        for c in ['j', 'j', ' ', 'j', 'j', 'j'] {
            a.on_key(press(KeyCode::Char(c)));
        }
        assert_eq!(rows(&a), Some((2, 3)));
        a.on_key(press(KeyCode::Char('g')));
        assert_eq!(rows(&a), Some((1, 2)));
        // The wheel may move the cursor out of the hunk, but not the range.
        a.on_mouse(wheel(MouseEventKind::ScrollDown), Some(Target::Diff));
        assert_eq!(rows(&a), Some((2, 3)));

        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Diff);
        assert_eq!(a.diff.as_ref().and_then(|d| d.anchor), None);
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
    }

    /// The diff of [`TWO_FILES`] with its first file folded.
    fn folded() -> App {
        let mut a = with_worktree();
        command(&mut a, 'v');
        a.on_server(diff_of(TWO_FILES));
        let diff = a.diff.as_mut().unwrap();
        diff.set_viewed(vec![true, false], 20);
        assert_eq!(diff.visible, [0, 6, 7, 8, 9]);
        a
    }

    #[test]
    fn diff_fold_is_stepped_over_by_the_keys() {
        let mut a = folded();
        let cursor = |a: &App| a.diff.as_ref().map(|d| d.cursor);
        for (c, row) in [
            ('j', 6),
            ('j', 7),
            ('k', 6),
            ('k', 0),
            ('G', 9),
            ('g', 0),
            (']', 6),
            ('[', 0),
        ] {
            a.on_key(press(KeyCode::Char(c)));
            assert_eq!(cursor(&a), Some(row), "{c}");
        }
        // A page of three rows on show.
        for (key, row) in [(KeyCode::PageDown, 8), (KeyCode::PageUp, 0)] {
            a.on_key(press(key));
            assert_eq!(cursor(&a), Some(row), "{key:?}");
        }
        a.on_key(press(KeyCode::Char(' ')));
        assert_eq!(a.diff.as_ref().and_then(|d| d.anchor), None);
    }

    #[test]
    fn diff_fold_scrolls_by_the_rows_on_show() {
        let lines = TWO_FILES.lines().map(str::to_owned).collect();
        let mut diff = DiffView::new(PaneId(1), lines, false);
        diff.move_to(3, 2);
        diff.set_viewed(vec![true, false], 2);
        // The cursor was in the file that folded.
        assert_eq!((diff.cursor, diff.offset), (0, 0));

        diff.move_to(9, 2);
        assert_eq!((diff.cursor, diff.offset), (9, 3));
        diff.move_by(-1, 2);
        assert_eq!((diff.cursor, diff.offset), (8, 3));
        // The wheel counts rows on show too, and takes the cursor along.
        diff.scroll_to(0, 2);
        assert_eq!((diff.cursor, diff.offset), (6, 0));
        diff.scroll_to(100, 2);
        assert_eq!((diff.cursor, diff.offset), (8, 3));

        diff.set_viewed(vec![false, false], 2);
        assert_eq!(diff.visible.len(), 10);
        // The top row stays on top.
        assert_eq!((diff.cursor, diff.offset), (8, 8));
    }

    #[test]
    fn diff_fold_leaves_ranges_below_it_alone() {
        let mut a = folded();
        let rows = |a: &App| a.diff.as_ref().map(DiffView::selected_rows);
        for c in [']', 'j', 'j', ' ', 'j', 'j'] {
            a.on_key(press(KeyCode::Char(c)));
        }
        assert_eq!(rows(&a), Some((8, 9)));
        for c in ['k', 'k', 'k'] {
            a.on_key(press(KeyCode::Char(c)));
        }
        assert_eq!(rows(&a), Some((7, 8)));
        a.on_mouse(wheel(MouseEventKind::ScrollUp), Some(Target::Diff));
        assert_eq!(rows(&a).map(|r| r.1), Some(8));
    }

    #[test]
    fn diff_fold_of_an_empty_diff_does_not_panic() {
        let mut diff = DiffView::new(PaneId(1), Vec::new(), false);
        diff.set_viewed(Vec::new(), 3);
        diff.move_to(5, 3);
        diff.move_by(-2, 3);
        diff.scroll_to(4, 3);
        assert_eq!((diff.cursor, diff.offset), (0, 0));
    }

    fn split_of(patch: &str) -> DiffView {
        let lines = patch.lines().map(str::to_owned).collect();
        let mut diff = DiffView::new(PaneId(1), lines, false);
        diff.set_split(true, 20);
        diff
    }

    #[test]
    fn diff_split_shows_a_pair_as_its_removed_row() {
        let more_removed = split_of("@@ -1,3 +1 @@\n-a\n-b\n-c\n+A");
        assert_eq!(more_removed.visible, [0, 1, 2, 3]);
        let mut more_added = split_of("@@ -1 +1,3 @@\n-a\n+A\n+B\n+C");
        assert_eq!(more_added.visible, [0, 1, 3, 4]);
        more_added.set_split(false, 20);
        assert_eq!(more_added.visible, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn diff_split_moves_a_hidden_cursor_and_anchor_to_their_partners() {
        let lines = "@@ -1,2 +1,2 @@\n-a\n-b\n+A\n+B".lines();
        let mut diff = DiffView::new(PaneId(1), lines.map(str::to_owned).collect(), false);
        diff.anchor = Some(3);
        diff.move_to(4, 20);
        diff.set_split(true, 20);
        assert_eq!((diff.anchor, diff.cursor), (Some(1), 2));
    }

    #[test]
    fn diff_split_selection_takes_in_the_partners() {
        let mut diff = split_of("diff --git a/x b/x\n@@ -1,4 +1,2 @@\n-a\n-b\n-c\n+A\n end");
        diff.move_to(2, 20);
        assert_eq!(diff.selected_rows(), (2, 5));
        // No partner, nothing to add.
        diff.move_to(3, 20);
        assert_eq!(diff.selected_rows(), (3, 3));
        let text = "fix".to_owned();
        let comment = review::comment(&diff.parsed, &diff.lines, (2, 5), text).unwrap();
        assert_eq!(comment.quote, ["-a", "-b", "-c", "+A"]);
        assert_eq!(comment.lines, Some(review::LineRef::New(1, 1)));

        let mut down = split_of("@@ -1,3 +1,3 @@\n top\n-a\n-b\n+A\n+B");
        down.anchor = Some(1);
        down.move_to(3, 20);
        assert_eq!(down.selected_rows(), (1, 5));
    }

    #[test]
    fn diff_split_default_follows_the_setting_and_the_code_width() {
        let one = "diff --git a/a b/a\n@@ -1 +1 @@\n-x\n+y\n";
        let two = format!("{one}diff --git a/b b/b\n@@ -1 +1 @@\n-x\n+y\n");
        for (setting, cols, patch, split) in [
            (DiffSplit::Auto, 119, one, false),
            (DiffSplit::Auto, 120, one, true),
            // The file panel takes its share first.
            (DiffSplit::Auto, 140, two.as_str(), false),
            (DiffSplit::Auto, 160, two.as_str(), true),
            (DiffSplit::On, 40, one, true),
            (DiffSplit::Off, 200, one, false),
        ] {
            let mut a = with_worktree();
            a.diff_split = setting;
            let size = Size { rows: 3, cols };
            let pane = PaneId(1);
            a.set_sizes(size, vec![PaneSize { pane, size }]);
            command(&mut a, 'v');
            a.on_server(diff_of(patch));
            let got = a.diff.as_ref().map(|d| d.split);
            assert_eq!(got, Some(split), "{setting:?} at {cols}");
        }
    }

    #[test]
    fn diff_split_toggle_survives_a_refresh() {
        let patch = "diff --git a/a b/a\n@@ -1 +1 @@\n-x\n+y\n";
        let mut a = with_worktree();
        a.diff_split = DiffSplit::Off;
        command(&mut a, 'v');
        a.on_server(diff_of(patch));
        a.on_key(press(KeyCode::Char('w')));
        a.on_server(diff_of(patch));
        let diff = a.diff.as_ref().unwrap();
        assert!(diff.split && !diff.visible.contains(&3));
        a.on_key(press(KeyCode::Char('w')));
        assert!(!a.diff.as_ref().unwrap().split);
    }

    #[test]
    fn diff_split_finds_the_comment_on_a_pair() {
        let mut a = with_worktree();
        command(&mut a, 'v');
        a.on_server(diff_of("diff --git a/a b/a\n@@ -1 +1 @@\n-x\n+y\n"));
        let diff = a.diff.as_mut().unwrap();
        diff.set_split(true, 20);
        diff.move_to(2, 20);
        a.save_comment("fix");
        assert_eq!(a.comment_at_cursor(false), Some(0));
    }

    #[test]
    fn diff_cursor_never_lands_on_a_hidden_row() {
        const PATCH: &str = "diff --git a/a b/a\nindex 1..2 100644\n--- a/a\n+++ b/a\n\
                             @@ -1 +1 @@\n-a\n+b\n\
                             diff --git a/b b/c\nsimilarity index 100%\n\
                             rename from b\nrename to c";
        let mut a = with_worktree();
        command(&mut a, 'v');
        a.on_server(diff_of(PATCH));
        let cursor = |a: &App| a.diff.as_ref().map(|d| d.cursor);
        assert_eq!(a.diff.as_ref().unwrap().visible, [0, 4, 5, 6, 7]);

        for (c, row) in [('j', 4), ('k', 0), ('G', 7), ('j', 7), ('g', 0)] {
            a.on_key(press(KeyCode::Char(c)));
            assert_eq!(cursor(&a), Some(row), "{c}");
        }
        for kind in [MouseEventKind::ScrollDown, MouseEventKind::ScrollUp] {
            a.on_mouse(wheel(kind), Some(Target::Diff));
            let diff = a.diff.as_ref().unwrap();
            assert!(diff.visible.contains(&diff.cursor), "{}", diff.cursor);
        }
        // A range from the file's header holds nothing but the header.
        a.on_key(press(KeyCode::Char('g')));
        a.on_key(press(KeyCode::Char(' ')));
        a.on_key(press(KeyCode::Char('j')));
        assert_eq!(cursor(&a), Some(0));
        a.on_key(press(KeyCode::Esc));

        // A newer diff that has a hidden row where the cursor was.
        a.on_key(press(KeyCode::Char('j')));
        a.on_server(diff_of(
            "diff --git a/a b/a\nnew file mode 100644\nindex 0..1\n--- /dev/null\n\
             +++ b/a\n@@ -0,0 +1 @@\n+a",
        ));
        assert_eq!(cursor(&a), Some(0));
    }

    fn view_state(a: &App) -> (usize, Vec<bool>) {
        let diff = a.diff.as_ref().unwrap();
        (diff.cursor, diff.viewed.clone())
    }

    #[test]
    fn diff_viewed_advances_and_unmarks() {
        let mut a = commenting();
        a.on_key(press(KeyCode::Char(' ')));
        a.on_key(press(KeyCode::Char('v')));
        assert_eq!(view_state(&a), (6, vec![true, false]));
        assert_eq!(a.diff.as_ref().and_then(|d| d.anchor), None);
        // Nothing is left below the last file.
        a.on_key(press(KeyCode::Char('v')));
        assert_eq!(view_state(&a), (6, vec![true, true]));
        assert_eq!(a.diff.as_ref().map(|d| d.visible.len()), Some(2));
        // Taking a mark back stays on the file.
        type_text(&mut a, "kv");
        assert_eq!(view_state(&a), (0, vec![false, true]));
        // The files already viewed are passed over.
        a.on_key(press(KeyCode::Char('v')));
        assert_eq!(view_state(&a), (0, vec![true, true]));
    }

    #[test]
    fn diff_viewed_needs_a_file() {
        let mut a = reviewing();
        a.on_key(press(KeyCode::Char('v')));
        assert_eq!(a.flash(), Some("there is no file here"));
    }

    #[test]
    fn diff_viewed_survives_closing_the_diff() {
        let mut a = commenting();
        type_text(&mut a, "vq");
        assert_eq!(a.diff, None);
        a.on_server(diff_of(TWO_FILES));
        assert_eq!(view_state(&a), (0, vec![true, false]));
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert!(a.viewed.is_empty());
    }

    #[test]
    fn diff_viewed_clears_when_the_file_changes() {
        let mut a = commenting();
        a.on_key(press(KeyCode::Char('v')));

        // Another file changes, and this one's hunk only moves.
        let other = TWO_FILES.replace("+y", "+z").replace("-9 +10", "-12 +13");
        a.on_server(diff_of(&other));
        assert_eq!(view_state(&a), (6, vec![true, false]));

        a.on_server(diff_of(&TWO_FILES.replace("+two", "+2")));
        assert_eq!(view_state(&a).1, [false, false]);
        // It doesn't come back with the old changes.
        a.on_server(diff_of(TWO_FILES));
        assert_eq!(view_state(&a).1, [false, false]);
    }

    #[test]
    fn diff_panel_click_jumps_to_the_file() {
        let mut a = commenting();
        let click = || mouse_at(MouseEventKind::Down(MouseButton::Left), 1, 1);
        let at = |a: &App| a.diff.as_ref().map(|d| (d.cursor, d.anchor));
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char(' ')));
        a.on_mouse(click(), Some(Target::DiffFile(1)));
        assert_eq!(at(&a), Some((6, None)));
        a.on_mouse(click(), Some(Target::DiffFile(0)));
        assert_eq!(at(&a), Some((0, None)));
        // The wheel over the panel still scrolls the diff.
        a.on_mouse(wheel(MouseEventKind::ScrollDown), Some(Target::DiffFile(0)));
        assert_eq!(a.diff.as_ref().map(|d| d.offset), Some(3));
        assert_eq!(a.mode, Mode::Diff);
    }

    fn type_text(a: &mut App, text: &str) {
        for c in text.chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
    }

    fn texts(a: &App) -> Vec<&str> {
        a.drafts
            .get(&PaneId(1))
            .map(|d| d.iter().map(|c| c.text.as_str()).collect())
            .unwrap_or_default()
    }

    /// The diff of [`TWO_FILES`], with the cursor on its first added line.
    fn commenting() -> App {
        let mut a = with_worktree();
        command(&mut a, 'v');
        a.on_server(ServerMsg::Diff {
            pane: PaneId(1),
            text: TWO_FILES.into(),
            truncated: false,
        });
        type_text(&mut a, "jjj");
        a
    }

    #[test]
    fn comment_is_added_edited_and_deleted() {
        let mut a = commenting();
        a.on_key(press(KeyCode::Char('c')));
        assert_eq!(a.mode, Mode::Prompt(PromptFor::Comment));
        type_text(&mut a, "why");
        assert!(a.on_paste("\r\nnot\x1b\nso".into()).is_empty());
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(a.mode, Mode::Diff);
        assert_eq!(a.diff.as_ref().map(|d| d.cursor), Some(3));
        assert_eq!(texts(&a), ["why not so"]);

        a.on_key(press(KeyCode::Char('c')));
        assert_eq!(a.input, "why not so");
        type_text(&mut a, "?");
        a.on_key(press(KeyCode::Enter));
        assert_eq!(texts(&a), ["why not so?"]);

        // A range ending on the same row adds a second one.
        type_text(&mut a, "k jc");
        assert_eq!(a.input, "");
        type_text(&mut a, "both");
        a.on_key(press(KeyCode::Enter));
        assert_eq!(texts(&a), ["why not so?", "both"]);
        assert_eq!(a.diff.as_ref().and_then(|d| d.anchor), None);

        a.on_key(press(KeyCode::Char('x')));
        assert_eq!(texts(&a), ["why not so?"]);

        // Closing the diff keeps the drafts; the pane going drops them.
        a.on_key(press(KeyCode::Char('q')));
        assert_eq!(texts(&a), ["why not so?"]);
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert!(a.drafts.is_empty());
    }

    #[test]
    fn comment_prompt_can_be_left_without_saving() {
        let mut a = commenting();
        for end in [KeyCode::Esc, KeyCode::Enter] {
            a.on_key(press(KeyCode::Char('c')));
            if end == KeyCode::Esc {
                type_text(&mut a, "no");
            }
            a.on_key(press(end));
            assert_eq!(a.mode, Mode::Diff);
            assert!(texts(&a).is_empty());
        }
        a.on_key(press(KeyCode::Char('c')));
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.diff, None);
    }

    #[test]
    fn comment_needs_a_file() {
        let mut a = reviewing();
        for c in ['c', 'x'] {
            a.toasts = Toasts::default();
            a.on_key(press(KeyCode::Char(c)));
            assert_eq!(a.mode, Mode::Diff, "{c}");
            assert_eq!(a.flash(), Some("there is no file here to comment on"));
        }
    }

    fn diff_of(text: &str) -> ServerMsg {
        ServerMsg::Diff {
            pane: PaneId(1),
            text: text.into(),
            truncated: false,
        }
    }

    #[test]
    fn diff_tokens_follow_the_highlight_flag() {
        let patch = "diff --git a/a.rs b/a.rs\n@@ -0,0 +1 @@\n+let a = 1;";
        for on in [true, false] {
            let mut a = with_worktree();
            a.diff_highlight = on;
            a.on_server(diff_of(patch));
            let tokens = &a.diff.as_ref().unwrap().tokens;
            assert_eq!(tokens.iter().any(|row| !row.is_empty()), on);
            assert_eq!(tokens.is_empty(), !on);
        }
    }

    #[test]
    fn diff_refresh_keeps_the_cursor_and_moves_comments() {
        let mut a = commenting();
        a.on_key(press(KeyCode::Char('c')));
        type_text(&mut a, "why");
        a.on_key(press(KeyCode::Enter));
        type_text(&mut a, " ");
        assert_eq!(
            a.on_key(press(KeyCode::Char('R'))),
            vec![Action::Send(ClientMsg::Diff { pane: PaneId(1) })]
        );

        a.on_server(diff_of(
            "diff --git a/a b/a\n@@ -1 +1,3 @@\n one\n+zero\n+two\n",
        ));
        let at = |a: &App| a.diff.as_ref().map(|d| (d.cursor, d.anchor));
        assert_eq!(at(&a), Some((3, None)));
        assert_eq!(a.drafts[&PaneId(1)][0].rows, (4, 4));

        // The cursor stays inside a diff that got shorter.
        a.on_server(diff_of("diff --git a/a b/a\n"));
        assert_eq!(at(&a), Some((0, None)));
        assert!(a.drafts[&PaneId(1)][0].outdated);

        // A reply that comes while typing is dropped.
        a.on_key(press(KeyCode::Char('c')));
        a.on_server(diff_of(TWO_FILES));
        assert_eq!(a.mode, Mode::Prompt(PromptFor::Comment));
        assert_eq!(a.diff.as_ref().map(|d| d.lines.len()), Some(1));

        // Reopening the diff finds the code again.
        a.on_key(press(KeyCode::Esc));
        a.on_key(press(KeyCode::Char('q')));
        a.on_server(diff_of(TWO_FILES));
        assert_eq!(a.drafts[&PaneId(1)][0].rows, (3, 3));
        assert!(!a.drafts[&PaneId(1)][0].outdated);
    }

    /// [`commenting`] with one comment, on an agent that takes pasted text.
    fn with_review(command: &str) -> App {
        let mut a = commenting();
        a.panes[0].info.command = vec![command.into()];
        a.on_server(ServerMsg::Snapshot {
            pane: PaneId(1),
            seq: 0,
            size: Size { rows: 3, cols: 40 },
            data: b"\x1b[?2004h".to_vec(),
        });
        a.on_key(press(KeyCode::Char('c')));
        type_text(&mut a, "why");
        a.on_key(press(KeyCode::Enter));
        a
    }

    fn pasted(actions: &[Action]) -> &str {
        match actions {
            [Action::Send(ClientMsg::Input { pane, data })] if *pane == PaneId(1) => {
                std::str::from_utf8(data).unwrap()
            }
            other => panic!("not one input: {other:?}"),
        }
    }

    fn enter() -> Action {
        Action::Send(ClientMsg::Input {
            pane: PaneId(1),
            data: b"\r".to_vec(),
        })
    }

    fn permission_prompt(a: &mut App) {
        let mut info = a.panes[0].info.clone();
        info.state = AgentState::Waiting;
        info.activity = Some(octo_protocol::Activity {
            kind: ActivityKind::Permission,
            text: "run rm".into(),
        });
        a.on_server(ServerMsg::PaneUpdated(info));
    }

    #[test]
    fn send_review_pastes_then_presses_enter() {
        let mut a = with_review("/usr/bin/claude");
        let actions = a.on_key(press(KeyCode::Char('s')));
        assert_eq!(
            pasted(&actions),
            "\x1b[200~Review comments on your changes:\n\na:2\n> +two\nwhy\x1b[201~"
        );
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.diff, None);
        assert!(a.drafts.is_empty());

        a.tick();
        assert!(a.take_actions().is_empty());
        std::thread::sleep(ENTER_DELAY);
        a.tick();
        assert_eq!(a.take_actions(), vec![enter()]);
        a.tick();
        assert!(a.take_actions().is_empty());
    }

    #[test]
    fn send_review_holds_the_enter_back_from_a_prompt() {
        let mut a = with_review("claude");
        a.on_key(press(KeyCode::Char('s')));
        permission_prompt(&mut a);
        std::thread::sleep(ENTER_DELAY);
        a.tick();
        assert!(!a.take_actions().contains(&enter()));
        assert_eq!(
            a.flash(),
            Some("review not submitted: the agent is asking for permission")
        );
    }

    #[test]
    fn send_review_to_a_shell_leaves_the_enter_to_the_user() {
        let mut a = with_review("/bin/zsh");
        assert_eq!(a.on_key(press(KeyCode::Char('s'))).len(), 1);
        assert_eq!(a.flash(), Some("review pasted, press Enter to send"));
        assert!(a.pending_enter.is_empty());
    }

    #[test]
    fn enters_for_two_panes_are_both_sent() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        for (i, pane) in [PaneId(1), PaneId(2)].into_iter().enumerate() {
            a.panes[i].info.command = vec!["claude".into()];
            a.on_server(ServerMsg::Snapshot {
                pane,
                seq: 0,
                size: Size { rows: 3, cols: 40 },
                data: b"\x1b[?2004h".to_vec(),
            });
        }
        assert!(a.paste_to_agent(PaneId(1), "a", "reply").is_some());
        assert!(a.paste_to_agent(PaneId(2), "b", "reply").is_some());
        // A new paste replaces the entry of its pane.
        assert!(a.paste_to_agent(PaneId(1), "c", "reply").is_some());
        assert_eq!(a.pending_enter.len(), 2);
        std::thread::sleep(ENTER_DELAY);
        a.tick();
        let enter_to = |pane| {
            Action::Send(ClientMsg::Input {
                pane,
                data: b"\r".to_vec(),
            })
        };
        assert_eq!(
            a.take_actions(),
            vec![enter_to(PaneId(2)), enter_to(PaneId(1))]
        );
        assert!(a.pending_enter.is_empty());
    }

    #[test]
    fn send_review_refusals_keep_the_comments() {
        let refused = |mut a: App, why: &str| {
            let drafts = a.drafts.clone();
            assert!(a.on_key(press(KeyCode::Char('s'))).is_empty(), "{why}");
            assert_eq!(a.flash(), Some(why));
            assert_eq!(a.mode, Mode::Diff, "{why}");
            assert_eq!(a.drafts, drafts);
        };

        refused(commenting(), "no comments to send");

        let mut exited = with_review("claude");
        exited.panes[0].info.state = AgentState::Exited { code: Some(0) };
        refused(exited, "can't send: the agent has exited");

        let mut asking = with_review("claude");
        permission_prompt(&mut asking);
        refused(asking, "can't send: the agent is asking for permission");

        let mut plain = with_review("claude");
        plain.on_server(ServerMsg::Snapshot {
            pane: PaneId(1),
            seq: 0,
            size: Size { rows: 3, cols: 40 },
            data: Vec::new(),
        });
        refused(plain, "can't send: the program doesn't accept pasted text");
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

    fn conflicted(command: &str) -> App {
        let mut a = with_worktree();
        a.panes[0].info.command = vec![command.into()];
        a.on_server(ServerMsg::Snapshot {
            pane: PaneId(1),
            seq: 0,
            size: Size { rows: 3, cols: 40 },
            data: b"\x1b[?2004h".to_vec(),
        });
        a
    }

    fn update_conflict() -> ServerMsg {
        ServerMsg::UpdateConflict {
            pane: PaneId(1),
            files: vec!["a.rs".into()],
        }
    }

    #[test]
    fn update_is_sent_without_asking() {
        let mut a = with_worktree();
        assert_eq!(
            command(&mut a, 'u'),
            vec![Action::Send(ClientMsg::Update { pane: PaneId(1) })]
        );
        assert_eq!(a.mode, Mode::Normal);
    }

    #[test]
    fn update_conflict_is_handed_to_the_agent_after_a_y() {
        let mut a = conflicted("claude");
        a.on_server(update_conflict());
        assert_eq!(a.mode, Mode::Confirm(Pending::Resolve(PaneId(1))));
        a.on_key(press(KeyCode::Esc));

        // `u` offers it again.
        assert!(command(&mut a, 'u').is_empty());
        let actions = a.on_key(press(KeyCode::Char('y')));
        assert!(pasted(&actions).contains("- a.rs"));
        std::thread::sleep(ENTER_DELAY);
        a.tick();
        assert_eq!(a.take_actions(), vec![enter()]);
    }

    #[test]
    fn merge_conflict_offers_an_update() {
        let mut a = conflicted("claude");
        a.on_server(ServerMsg::MergeConflict {
            pane: PaneId(1),
            files: vec!["a.rs".into()],
        });
        assert_eq!(a.mode, Mode::Confirm(Pending::Update(PaneId(1))));
        assert_eq!(
            a.on_key(press(KeyCode::Char('y'))),
            vec![Action::Send(ClientMsg::Update { pane: PaneId(1) })]
        );
    }

    #[test]
    fn conflicts_are_only_named_for_a_shell_or_a_busy_screen() {
        let mut shell = conflicted("/bin/zsh");
        shell.on_server(update_conflict());
        assert_eq!(shell.mode, Mode::Normal);
        assert_eq!(shell.flash(), Some("update conflict in a.rs"));
        assert!(command(&mut shell, 'u').is_empty());
        assert_eq!(shell.mode, Mode::Normal);

        let mut away = conflicted("claude");
        away.on_server(ServerMsg::MergeConflict {
            pane: PaneId(2),
            files: vec!["b.rs".into()],
        });
        assert_eq!(away.mode, Mode::Normal);
        assert_eq!(away.flash(), Some("merge conflict in b.rs"));
    }

    #[test]
    fn review_commands_need_a_worktree() {
        for c in ['v', 'm', 'X', 'u'] {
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

    fn picking() -> App {
        let mut a = two();
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('t')));
        a
    }

    fn preset(i: usize) -> (&'static str, Theme) {
        Theme::presets().nth(i).unwrap()
    }

    #[test]
    fn theme_pick_opens_on_the_saved_theme_and_previews() {
        let mut a = two();
        a.saved_theme = preset(2).1;
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('t')));
        assert_eq!(a.mode, Mode::ThemePick { selected: 2 });
        a.on_key(press(KeyCode::Down));
        assert_eq!(a.theme(), preset(3).1);
        a.on_key(press(KeyCode::Char('k')));
        assert_eq!(a.theme(), preset(2).1);
        assert_eq!(a.saved_theme, preset(2).1);
    }

    #[test]
    fn theme_pick_cancel_drops_the_preview() {
        for code in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('t')] {
            let mut a = picking();
            a.on_key(press(KeyCode::Char('j')));
            assert_eq!(a.on_key(press(code)), vec![]);
            assert_eq!(a.mode, Mode::Normal);
            assert_eq!(a.theme(), Theme::default());
        }
    }

    #[test]
    fn theme_pick_apply_keeps_it_and_asks_to_save() {
        let mut a = picking();
        a.on_key(press(KeyCode::Down));
        let (name, theme) = preset(1);
        assert_eq!(
            a.on_key(press(KeyCode::Enter)),
            vec![Action::SaveTheme(name)]
        );
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.saved_theme, theme);
        a.theme_saved(name, Ok(()));
        assert_eq!(a.flash(), Some(format!("theme: {name}").as_str()));
        a.theme_saved(name, Err("read-only".into()));
        assert_eq!(a.flash(), Some("theme not saved: read-only"));
        assert_eq!(a.saved_theme, theme);
    }

    #[test]
    fn theme_pick_selection_stops_at_the_ends() {
        let mut a = picking();
        a.on_key(press(KeyCode::Up));
        assert_eq!(a.mode, Mode::ThemePick { selected: 0 });
        let len = Theme::presets().len();
        for _ in 0..len + 1 {
            a.on_key(press(KeyCode::Down));
        }
        assert_eq!(a.mode, Mode::ThemePick { selected: len - 1 });
    }

    #[test]
    fn theme_pick_mouse_moves_applies_and_cancels() {
        let wheel = |kind| MouseEvent { kind, ..click() };
        let mut a = picking();
        a.on_mouse(wheel(MouseEventKind::ScrollDown), None);
        assert_eq!(a.mode, Mode::ThemePick { selected: 1 });
        a.on_mouse(wheel(MouseEventKind::ScrollUp), None);
        assert_eq!(a.mode, Mode::ThemePick { selected: 0 });

        a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
        assert_eq!(a.focused(), Some(PaneId(1)));
        assert_eq!(a.mode, Mode::ThemePick { selected: 0 });
        assert_eq!(
            a.on_mouse(click(), Some(Target::ThemeRow(3))),
            vec![Action::SaveTheme(preset(3).0)]
        );
        assert_eq!(a.saved_theme, preset(3).1);

        let mut a = picking();
        a.on_mouse(wheel(MouseEventKind::ScrollDown), None);
        a.on_mouse(click(), Some(Target::ThemeOutside));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.theme(), Theme::default());
    }

    #[test]
    fn theme_pick_interrupted_by_a_new_workspace_drops_the_preview() {
        let mut a = two();
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('C')));
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('t')));
        a.on_key(press(KeyCode::Down));
        assert_eq!(a.theme(), preset(1).1);
        a.on_server(ServerMsg::WorkspaceAdded(ws(2, "two")));
        a.on_server(ServerMsg::WorkspaceCreated {
            workspace: WorkspaceId(2),
        });
        assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(2))));
        assert_eq!(a.theme(), Theme::default());
    }

    fn open_palette_with(a: &mut App, query: &str) {
        a.on_key(a.prefix.key());
        a.on_key(press(KeyCode::Char(':')));
        for c in query.chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
    }

    fn palette_selection(a: &App) -> Option<PaletteRow> {
        match a.mode {
            Mode::Palette { selected } => selected,
            mode => panic!("palette is closed: {mode:?}"),
        }
    }

    #[test]
    fn palette_restarts_only_an_exited_agent() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        let row = PaletteRow::Command(Command::Restart);
        assert!(a.palette_pick(row).is_empty());
        assert_eq!(a.flash(), Some("only an exited agent can restart"));

        a.on_server(ServerMsg::PaneUpdated(info(
            1,
            AgentState::Exited { code: Some(1) },
        )));
        let restart = ClientMsg::Restart {
            pane: PaneId(1),
            fresh: false,
        };
        assert_eq!(a.palette_pick(row), vec![Action::Send(restart)]);
    }

    #[test]
    fn palette_starts_on_the_most_urgent_other_agent() {
        let mut a = app(vec![
            info(1, AgentState::Waiting),
            info(2, AgentState::Idle),
            info(3, AgentState::Waiting),
        ]);
        open_palette_with(&mut a, "");
        let pane = |id| PaletteLine::Row(PaletteRow::Pane(PaneId(id)));
        // The focused one is last although it is waiting too.
        assert_eq!(
            a.palette_lines()[..4],
            [PaletteLine::Heading("Agents"), pane(3), pane(2), pane(1)]
        );
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused(), Some(PaneId(3)));
    }

    #[test]
    fn palette_goes_to_a_pane_in_another_workspace() {
        let mut a = two_workspaces();
        open_palette_with(&mut a, "p4 two");
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.current, WorkspaceId(2));
        assert_eq!(a.focused(), Some(PaneId(4)));
        assert_eq!(a.input, "");
    }

    #[test]
    fn palette_puts_the_best_group_first() {
        let mut pane = info(1, AgentState::Idle);
        pane.name = "azxoxoxm".into();
        let mut a = app(vec![pane]);
        open_palette_with(&mut a, "zoom");
        assert_eq!(
            palette_selection(&a),
            Some(PaletteRow::Command(Command::Zoom))
        );
        a.on_key(press(KeyCode::Enter));
        assert!(a.zoomed);
    }

    #[test]
    fn palette_asks_before_closing_and_discarding() {
        let mut pane = info(1, AgentState::Idle);
        pane.branch = Some("octo/p1".into());
        for (query, pending) in [
            ("close agent", Pending::ClosePane(PaneId(1))),
            ("discard", Pending::Discard(PaneId(1))),
        ] {
            let mut a = app(vec![pane.clone()]);
            open_palette_with(&mut a, query);
            assert!(a.on_key(press(KeyCode::Enter)).is_empty());
            assert_eq!(a.mode, Mode::Confirm(pending));
        }
    }

    #[test]
    fn palette_runs_nothing_when_the_selected_row_is_gone() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        open_palette_with(&mut a, "");
        assert_eq!(palette_selection(&a), Some(PaletteRow::Pane(PaneId(2))));
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(palette_selection(&a), Some(PaletteRow::Pane(PaneId(1))));
    }

    #[test]
    fn palette_keys_move_edit_and_close() {
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        open_palette_with(&mut a, "");
        let first = palette_selection(&a);
        a.on_key(press(KeyCode::Down));
        assert_ne!(palette_selection(&a), first);
        a.on_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
        assert_eq!(palette_selection(&a), first);
        a.on_key(press(KeyCode::Char('q')));
        a.on_key(press(KeyCode::Char('q')));
        assert_eq!(palette_selection(&a), None);
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        a.on_key(press(KeyCode::Backspace));
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.input, "");
    }

    #[test]
    fn palette_paste_filters() {
        let mut a = two_workspaces();
        open_palette_with(&mut a, "");
        assert!(a.on_paste("p3\n".into()).is_empty());
        assert_eq!(palette_selection(&a), Some(PaletteRow::Pane(PaneId(3))));
    }

    #[test]
    fn palette_mouse_picks_moves_and_closes() {
        let mouse = |kind, column, row| MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        let click = || mouse(MouseEventKind::Down(MouseButton::Left), 0, 0);
        let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
        open_palette_with(&mut a, "");
        let first = palette_selection(&a);
        a.on_mouse(mouse(MouseEventKind::ScrollDown, 0, 0), None);
        assert_ne!(palette_selection(&a), first);
        a.on_mouse(mouse(MouseEventKind::ScrollUp, 0, 0), None);
        assert_eq!(palette_selection(&a), first);
        // A heading does nothing.
        a.on_mouse(click(), None);
        assert_eq!(palette_selection(&a), first);
        a.on_mouse(click(), Some(Target::PaletteOutside));
        assert_eq!(a.mode, Mode::Normal);
        open_palette_with(&mut a, "");
        a.on_mouse(
            click(),
            Some(Target::PaletteRow(PaletteRow::Pane(PaneId(2)))),
        );
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused(), Some(PaneId(2)));
    }

    fn selected(a: &App) -> Option<PaneId> {
        match a.mode {
            Mode::Board { selected } => a.board_selected(selected),
            mode => panic!("not on the board: {mode:?}"),
        }
    }

    fn open_board(a: &mut App) {
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('B')));
    }

    fn worktree(info: PaneInfo) -> PaneInfo {
        PaneInfo {
            branch: Some("octo/p".into()),
            changes: Some(DiffStat {
                files: 1,
                insertions: 1,
                deletions: 0,
            }),
            ..info
        }
    }

    #[test]
    fn board_cards_settle_like_sidebar_groups() {
        let mut a = app(vec![agent(1, AgentState::Working)]);
        let update = |a: &mut App, state, state_since| {
            a.on_server(ServerMsg::PaneUpdated(PaneInfo {
                state_since,
                ..worktree(agent(1, state))
            }));
        };
        let now = octo_protocol::now_ms();
        update(&mut a, AgentState::Idle, now);
        assert_eq!(a.board_columns()[0], [PaneId(1)], "still held");
        a.panes[0].info.state_since = now - GROUP_HOLD_MS;
        a.tick();
        assert_eq!(a.board_columns()[2], [PaneId(1)]);
        update(&mut a, AgentState::Waiting, now);
        assert_eq!(a.board_columns()[1], [PaneId(1)], "needs the user");
    }

    #[test]
    fn board_lists_oldest_first_and_counts_the_quiet() {
        let since = |id, state, state_since| PaneInfo {
            state_since,
            command: vec!["claude".into()],
            ..info(id, state)
        };
        let a = app(vec![
            since(1, AgentState::Working, 20),
            since(2, AgentState::Working, 10),
            since(3, AgentState::Working, 20),
            since(4, AgentState::Idle, 0),
            since(5, AgentState::Exited { code: Some(0) }, 0),
            since(6, AgentState::Exited { code: Some(1) }, 0),
            info(7, AgentState::Idle),
        ]);
        assert_eq!(a.board_columns()[0], [PaneId(2), PaneId(1), PaneId(3)]);
        assert_eq!(a.board_quiet(), (1, 2), "the shell is not counted");
    }

    fn agent(id: u32, state: AgentState) -> PaneInfo {
        PaneInfo {
            command: vec!["claude".into()],
            ..info(id, state)
        }
    }

    #[test]
    fn board_keys_move_between_cards_and_open_one() {
        let mut a = app(vec![
            agent(1, AgentState::Working),
            agent(2, AgentState::Working),
            agent(3, AgentState::Working),
            worktree(agent(4, AgentState::Idle)),
        ]);
        open_board(&mut a);
        assert_eq!(selected(&a), Some(PaneId(1)));
        let mut go = |code| {
            a.on_key(press(code));
            selected(&a).map(|id| id.0)
        };
        assert_eq!(go(KeyCode::Char('j')), Some(2));
        assert_eq!(go(KeyCode::Down), Some(3));
        assert_eq!(go(KeyCode::Down), Some(3));
        // Needs you is empty and skipped; the row is clamped.
        assert_eq!(go(KeyCode::Char('l')), Some(4));
        assert_eq!(go(KeyCode::Right), Some(4));
        assert_eq!(go(KeyCode::Left), Some(1));
        assert_eq!(go(KeyCode::Up), Some(1));
        assert_eq!(go(KeyCode::Char('l')), Some(4));
        a.on_key(press(KeyCode::Enter));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused(), Some(PaneId(4)));
    }

    #[test]
    fn board_closes_and_survives_having_no_cards() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        for code in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('B')] {
            open_board(&mut a);
            for other in [KeyCode::Char('j'), KeyCode::Char('l'), KeyCode::Enter] {
                a.on_key(press(other));
                assert_eq!(selected(&a), None);
            }
            a.on_key(press(code));
            assert_eq!(a.mode, Mode::Normal);
        }
    }

    #[test]
    fn board_mouse_scrolls_and_opens_cards() {
        let mut a = app(vec![
            agent(1, AgentState::Working),
            agent(2, AgentState::Working),
        ]);
        open_board(&mut a);
        let mouse = |kind| MouseEvent {
            kind,
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        a.on_mouse(mouse(MouseEventKind::ScrollDown), None);
        assert_eq!(selected(&a), Some(PaneId(2)));
        a.on_mouse(mouse(MouseEventKind::ScrollUp), None);
        assert_eq!(selected(&a), Some(PaneId(1)));
        let click = mouse(MouseEventKind::Down(MouseButton::Left));
        a.on_mouse(click, Some(Target::BoardOutside));
        assert_eq!(selected(&a), Some(PaneId(1)));
        a.on_mouse(click, Some(Target::BoardCard(PaneId(2))));
        assert_eq!((a.mode, a.focused()), (Mode::Normal, Some(PaneId(2))));
    }

    #[test]
    fn board_stage_keys_act_on_the_selected_agent() {
        let with_pr = PaneInfo {
            pr: Some(PullRequest {
                number: 7,
                url: String::new(),
                branch: "p".into(),
            }),
            ..worktree(agent(2, AgentState::Working))
        };
        let mut a = app(vec![agent(1, AgentState::Working), with_pr]);
        let pane = PaneId(2);
        let mut on = |id: u32, key| {
            a.mode = Mode::Board {
                selected: Some(PaneId(id)),
            };
            let actions = a.on_key(press(KeyCode::Char(key)));
            (actions, a.mode, a.focused())
        };
        for key in ['v', 'm', 'P', 'f'] {
            let (actions, mode, _) = on(1, key);
            assert!(actions.is_empty());
            assert!(matches!(mode, Mode::Board { .. }), "{key}");
        }
        let (actions, mode, focused) = on(2, 'v');
        assert_eq!(actions, [Action::Send(ClientMsg::Diff { pane })]);
        assert_eq!((mode, focused), (Mode::Normal, Some(pane)));
        assert_eq!(on(2, 'm').1, Mode::Confirm(Pending::Merge(pane)));
        assert!(!on(2, 'P').0.is_empty(), "opens the pull request");
        assert_eq!(on(2, 'f').1, Mode::Normal);
    }
}
