//! What the UI can be doing, and what it asks its caller to do.

use octo_protocol::{Activity, CatchUp, ClientMsg, PaneId, WorkspaceId};

use crate::palette::PaletteRow;
use crate::split::Dir;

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
    /// Open this URL in the browser.
    OpenLink(String),
    /// Keep the theme of this name for future sessions.
    SaveTheme(String),
    /// Read the custom themes again and pass them to [`App::themes_loaded`].
    LoadThemes,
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
    pub(super) since: u64,
    pub(super) activity: Option<Activity>,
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
