use std::fmt;

use serde::{Deserialize, Serialize};

/// Identifies a pane for the lifetime of a daemon. Never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PaneId(pub u32);

impl fmt::Display for PaneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl std::str::FromStr for PaneId {
    type Err = std::num::ParseIntError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse().map(PaneId)
    }
}

/// Terminal size in character cells. Both fields are at least 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub rows: u16,
    pub cols: u16,
}

/// The size of one pane's tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneSize {
    pub pane: PaneId,
    pub size: Size,
}

impl Size {
    pub const DEFAULT: Size = Size { rows: 24, cols: 80 };

    /// Returns a size with both dimensions clamped to at least 1.
    pub fn clamped(rows: u16, cols: u16) -> Size {
        Size {
            rows: rows.max(1),
            cols: cols.max(1),
        }
    }
}

/// What an agent in a pane is doing (ADR 0003).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentState {
    /// Spawned, no output yet.
    Starting,
    /// Producing output or reported busy by a hook.
    Working,
    /// Stopped after doing work, or asked for input: needs the user.
    Waiting,
    /// Nothing happening since the user last interacted.
    Idle,
    /// The process exited. `code` is `None` if it was killed by a signal.
    Exited { code: Option<u32> },
}

impl AgentState {
    pub fn is_exited(self) -> bool {
        matches!(self, AgentState::Exited { .. })
    }

    pub fn needs_attention(self) -> bool {
        matches!(self, AgentState::Waiting)
    }

    pub fn label(self) -> &'static str {
        match self {
            AgentState::Starting => "starting",
            AgentState::Working => "working",
            AgentState::Waiting => "waiting",
            AgentState::Idle => "idle",
            AgentState::Exited { .. } => "exited",
        }
    }
}

/// A state report sent by an agent's own hook system via `octo hook`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HookEvent {
    Working,
    Waiting,
    Idle,
    /// The agent has been idle for a while. Ends a turn whose end wasn't
    /// reported, and says nothing new otherwise.
    Reminder,
}

/// What kind of thing an agent is doing or waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityKind {
    /// A tool call is running.
    Tool,
    /// The agent needs the user's permission.
    Permission,
    /// The agent finished its turn.
    TurnDone,
    /// The agent asks something in a dialog.
    Question,
}

/// One line describing what an agent is doing, taken from its hook payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    pub kind: ActivityKind,
    pub text: String,
}

/// A file the agent changed, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTouch {
    pub path: String,
    /// Unix epoch milliseconds (see [`now_ms`](crate::now_ms)).
    pub at: u64,
}

/// Size of a worktree's changes against the commit its branch started at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffStat {
    /// Changed files, including untracked ones.
    pub files: u32,
    /// Lines added to tracked files.
    pub insertions: u32,
    /// Lines removed from tracked files.
    pub deletions: u32,
}

/// Where a worktree stands against its base branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseStatus {
    pub branch: String,
    /// Commits of the base branch the worktree doesn't have.
    pub behind: u32,
    /// Files with unresolved conflicts.
    pub conflicts: Vec<String>,
}

/// Files a pane's worktree changes that another worktree on the same base
/// branch changes too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overlap {
    /// The other pane.
    pub pane: PaneId,
    /// Shared paths, relative to the repository; long lists are cut short.
    pub files: Vec<String>,
    /// How many paths are shared, including those cut from `files`.
    pub total: u32,
}

/// A GitHub pull request opened from a pane's worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    pub number: u64,
    pub url: String,
    /// Name of the branch on the remote, which can differ from the local one.
    pub branch: String,
}

/// Whether a pull request is still open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrState {
    Open,
    Merged,
    Closed,
}

/// The combined result of a pull request's checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrChecks {
    /// The head commit has no checks.
    None,
    /// At least one check hasn't finished.
    Pending,
    Passing,
    /// Every check finished and at least one failed.
    Failing,
}

/// Where a pull request stands, as last asked of GitHub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrStatus {
    pub state: PrState,
    pub checks: PrChecks,
    /// A reviewer asked for changes on the current head commit.
    pub changes_requested: bool,
    pub approved: bool,
}

/// Something on a pull request that needs the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrTrouble {
    ChecksFailed,
    ChangesRequested,
}

impl PrStatus {
    fn checks_failed(&self) -> bool {
        self.state == PrState::Open && self.checks == PrChecks::Failing
    }

    fn wants_changes(&self) -> bool {
        self.state == PrState::Open && self.changes_requested
    }

    /// The trouble to show. Only open pull requests have any.
    pub fn trouble(&self) -> Option<PrTrouble> {
        if self.checks_failed() {
            Some(PrTrouble::ChecksFailed)
        } else if self.wants_changes() {
            Some(PrTrouble::ChangesRequested)
        } else {
            None
        }
    }

    /// The trouble that has appeared since `before`.
    pub fn new_trouble(&self, before: Option<&PrStatus>) -> Option<PrTrouble> {
        if self.checks_failed() && !before.is_some_and(PrStatus::checks_failed) {
            Some(PrTrouble::ChecksFailed)
        } else if self.wants_changes() && !before.is_some_and(PrStatus::wants_changes) {
            Some(PrTrouble::ChangesRequested)
        } else {
            None
        }
    }
}

/// What an agent did since the latest prompt it was given, read from its own
/// transcript. The text is the agent's and the user's, so it can't be trusted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatchUp {
    /// The latest prompt, or `None` if the transcript shows none.
    pub prompt: Option<String>,
    /// The agent's latest reply to it.
    pub message: Option<String>,
    /// Shell commands run since the prompt.
    pub commands: u32,
    /// Files changed since the prompt, newest first; only some of them.
    pub files: Vec<String>,
    /// How many files changed, including those left out of `files`.
    pub total_files: u32,
}

/// What a pull request's checks and reviewers complain about. All of it is
/// text written by others, so it can't be trusted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrFeedback {
    pub failures: Vec<CheckFailure>,
    pub reviews: Vec<ReviewNote>,
}

/// A check that failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckFailure {
    pub name: String,
    pub url: String,
    /// End of the failed steps' output; only GitHub Actions has it.
    pub log: Option<String>,
}

/// A reviewer's remark, about a line if it has a `path`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewNote {
    pub author: String,
    pub path: Option<String>,
    pub line: Option<u32>,
    pub body: String,
}

/// An open GitHub issue. Its text is written by others, so it can't be trusted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueSummary {
    pub number: u64,
    pub title: String,
    pub labels: Vec<String>,
    /// Login names.
    pub assignees: Vec<String>,
    /// When it last changed, as GitHub reports it.
    pub updated: String,
}

/// What the daemon can tell about a folder without the network.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoInfo {
    /// Whether the folder is in a git repository.
    pub repo: bool,
    /// `None` on a detached HEAD.
    pub branch: Option<String>,
    /// Files with uncommitted changes, untracked ones included.
    pub changed: u32,
    pub git_missing: bool,
    /// Names of the agent profiles whose command isn't installed.
    pub missing_profiles: Vec<String>,
}

/// What GitHub says about a repository. Failures are values, not errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GithubStatus {
    /// Not a repository with a `github.com` remote.
    NoRemote,
    /// The `gh` command is missing.
    NotInstalled,
    NotLoggedIn,
    /// `gh` failed for another reason.
    Unavailable,
    OpenIssues(u32),
}

/// Identifies a workspace (a named group of panes) for the lifetime of a daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WorkspaceId(pub u32);

impl fmt::Display for WorkspaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl std::str::FromStr for WorkspaceId {
    type Err = std::num::ParseIntError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse().map(WorkspaceId)
    }
}

/// Public description of a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub id: WorkspaceId,
    pub name: String,
    /// Default working directory for agents spawned in this workspace.
    pub cwd: Option<String>,
    /// Its place among the workspaces; ties go by `id`.
    pub order: u32,
}

/// Where one item of an agent's todo list stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
}

/// One item of an agent's todo list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: String,
    pub text: String,
    pub status: TodoStatus,
}

/// A change to an agent's todo list, taken from its hook payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TodoOp {
    /// The whole list; an empty one clears it.
    Replace(Vec<TodoItem>),
    Add(TodoItem),
    /// Change the item with this id; `None` leaves the field as it is.
    Update {
        id: String,
        status: Option<TodoStatus>,
        text: Option<String>,
    },
    Remove {
        id: String,
    },
}

/// How far an agent is through its todo list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoProgress {
    pub done: u16,
    pub total: u16,
    /// Text of the first item in progress, if any.
    pub current: Option<String>,
}

/// How much of its context window and how many tokens an agent has used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Tokens in the context window as of the last reply.
    pub context: u64,
    /// Size of the context window, if known.
    pub window: Option<u64>,
    /// Uncached input tokens over the session.
    pub input: u64,
    /// Output tokens over the session.
    pub output: u64,
    /// How full the context is in percent, as the agent itself reports it
    /// (ADR 0070). When known, it is shown instead of `context / window`.
    pub used_percent: Option<u8>,
}

impl TokenUsage {
    /// How full the context is, in percent: what the agent reported (ADR 0070),
    /// else the tokens in the window divided by its size. `None` if neither is known.
    pub fn percent(&self) -> Option<u128> {
        self.used_percent.map(u128::from).or_else(|| {
            let window = self.window.filter(|&w| w > 0)?;
            Some(u128::from(self.context) * 100 / u128::from(window))
        })
    }
}

/// A sub-agent an agent has running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subagent {
    /// Id of the tool call that started it.
    pub id: String,
    /// The sub-agent type, e.g. `Explore`.
    pub kind: String,
    /// Short description of its task.
    pub text: String,
    /// When it started, in Unix epoch milliseconds (see [`now_ms`](crate::now_ms)).
    pub since: u64,
}

/// A change to an agent's running sub-agents, taken from its hook payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubagentOp {
    Start {
        id: String,
        kind: String,
        text: String,
    },
    /// A background sub-agent got the id its later events carry.
    Rename {
        id: String,
        to: String,
    },
    Stop {
        id: String,
    },
    /// Drop every sub-agent not listed.
    Retain {
        ids: Vec<String>,
    },
}

/// Public description of a pane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneInfo {
    pub id: PaneId,
    /// The workspace the pane lives in.
    pub workspace: WorkspaceId,
    /// Display name, e.g. the agent profile name.
    pub name: String,
    /// Agent profile the pane was spawned from.
    pub profile: String,
    pub command: Vec<String>,
    /// Folder the pane was started in; for a shell, the one it is in now.
    pub cwd: Option<String>,
    pub state: AgentState,
    /// Last window title the program set (OSC 0/2), if any.
    pub title: Option<String>,
    /// Git branch of the pane's own worktree, if it was spawned with one.
    pub branch: Option<String>,
    /// What the worktree has changed, once the server has measured it.
    pub changes: Option<DiffStat>,
    /// `None` until the server has measured it, or without a base branch.
    pub base: Option<BaseStatus>,
    /// Other panes changing the same files.
    pub overlaps: Vec<Overlap>,
    /// The pull request opened from the worktree, if any.
    pub pr: Option<PullRequest>,
    /// `None` until the server has asked GitHub about `pr`.
    pub pr_status: Option<PrStatus>,
    /// The pane was brought back from a previous daemon's saved state.
    pub restored: bool,
    /// When `state` last changed, in Unix epoch milliseconds (see [`now_ms`](crate::now_ms)).
    pub state_since: u64,
    /// When the pane was spawned, Unix epoch ms; 0 if unknown.
    pub spawned_at: u64,
    /// What the agent is doing right now, as last reported by its hooks.
    pub activity: Option<Activity>,
    /// Summary of the agent's todo list; `None` when it has none.
    pub todos: Option<TodoProgress>,
    /// Sub-agents running now, oldest first.
    pub subagents: Vec<Subagent>,
    /// Prompts waiting for the agent's turn to end, next one first.
    pub queued: Vec<String>,
    /// Context and token usage, once read from the agent's transcript.
    pub usage: Option<TokenUsage>,
    /// Files the agent's hooks reported changing, newest first.
    pub touched: Vec<FileTouch>,
    /// Files git reports as changed in the pane's worktree.
    pub changed_files: Vec<String>,
    /// Number of the GitHub issue the pane was started from, if any.
    pub issue: Option<u64>,
    /// Where the user put the pane among those of its workspace, lowest
    /// first; its id until it is moved.
    pub order: u32,
    /// Whether the user keeps the pane at the top of its workspace.
    pub pinned: bool,
}

impl PaneInfo {
    /// Whether the pane is waiting for the user, or its pull request is in
    /// trouble and no agent is busy with it.
    pub fn needs_attention(&self) -> bool {
        match self.state {
            AgentState::Working | AgentState::Exited { .. } => false,
            AgentState::Waiting => true,
            AgentState::Starting | AgentState::Idle => {
                self.pr_status.and_then(|status| status.trouble()).is_some()
            }
        }
    }
}

/// Request to start a new pane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnRequest {
    /// Agent profile name (e.g. `claude`, `codex`, `shell`).
    pub profile: String,
    /// Overrides the profile's command when non-empty.
    pub command: Vec<String>,
    /// Display name; defaults to the profile name.
    pub name: Option<String>,
    pub cwd: Option<String>,
    /// Extra environment variables for the process.
    pub env: Vec<(String, String)>,
    /// Run the pane in a new git worktree of the repository containing `cwd`.
    pub worktree: bool,
    /// Initial task for the agent; never saved or replayed on restore.
    pub prompt: Option<String>,
    /// Workspace to spawn into; `None` means the lowest-id workspace.
    pub workspace: Option<WorkspaceId>,
    /// Start on this GitHub issue: the daemon fetches it, builds the prompt
    /// (`prompt` becomes a note added to it) and makes a worktree.
    pub issue: Option<u64>,
}

impl SpawnRequest {
    pub fn profile(profile: impl Into<String>) -> Self {
        SpawnRequest {
            profile: profile.into(),
            command: Vec::new(),
            name: None,
            cwd: None,
            env: Vec::new(),
            worktree: false,
            prompt: None,
            workspace: None,
            issue: None,
        }
    }
}

/// How a client intends to use its connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientKind {
    /// Interactive frontend: receives snapshots, output and pane updates.
    Attach,
    /// Request/response only (CLI commands, hooks).
    Control,
}

/// A state a script can wait for with [`ClientMsg::Wait`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitFor {
    Working,
    Waiting,
    Idle,
    Exited,
}

impl WaitFor {
    /// Whether `state` is the state this target names.
    pub fn matches(&self, state: &AgentState) -> bool {
        matches!(
            (self, state),
            (WaitFor::Working, AgentState::Working)
                | (WaitFor::Waiting, AgentState::Waiting)
                | (WaitFor::Idle, AgentState::Idle)
                | (WaitFor::Exited, AgentState::Exited { .. })
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMsg {
    Hello {
        protocol_version: u32,
        kind: ClientKind,
    },
    Spawn(SpawnRequest),
    Input {
        pane: PaneId,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    /// Resize panes (last client to resize wins, per pane). `default` is the
    /// full term area, used for new and restored panes; `panes` lists the
    /// panes whose size changed. Unlisted panes keep their size.
    Resize {
        default: Size,
        panes: Vec<PaneSize>,
    },
    /// Kill the pane's process (if running) and remove the pane.
    Close {
        pane: PaneId,
    },
    /// Start an exited pane's command again in place; `fresh` skips resuming
    Restart {
        pane: PaneId,
        fresh: bool,
    },
    Hook {
        pane: PaneId,
        /// `None` reports only `subagent`, leaving the pane's state and
        /// activity as they are.
        event: Option<HookEvent>,
        /// The agent's own conversation id, used to resume it after a restart.
        session: Option<String>,
        /// What the agent is doing; replaces the previous activity (`None` clears it).
        activity: Option<Activity>,
        /// A change to the agent's todo list (`None` leaves it as it is).
        todo: Option<TodoOp>,
        /// A change to the running sub-agents (`None` leaves them as they are).
        subagent: Option<SubagentOp>,
        /// Path of the agent's own transcript, which token usage is read from.
        transcript: Option<String>,
        /// A file the agent is about to change.
        file: Option<String>,
    },
    /// A Claude Code agent's context window, as Claude Code reports it to
    /// `octo statusline` (ADR 0069, 0070).
    ContextWindow {
        pane: PaneId,
        /// Size of the window; `None` (or 0) leaves the known size as it is.
        window: Option<u64>,
        /// Claude Code's `used_percentage`, rounded; `None` clears it.
        used: Option<u8>,
    },
    ListPanes,
    /// Hold `text` and send it to the pane's agent once its turn ends.
    Queue {
        pane: PaneId,
        text: String,
    },
    /// Drop the pane's queued prompts.
    ClearQueue {
        pane: PaneId,
    },
    /// Ask for the changes in a pane's worktree.
    Diff {
        pane: PaneId,
    },
    /// Squash-merge a pane's worktree into its base branch and close the pane.
    Merge {
        pane: PaneId,
    },
    /// Merge the base branch into a pane's worktree. The reply is
    /// [`ServerMsg::Notice`], or [`ServerMsg::UpdateConflict`].
    Update {
        pane: PaneId,
    },
    /// Close the pane and delete its worktree and branch, with any changes.
    Discard {
        pane: PaneId,
    },
    /// Push a pane's worktree and open a pull request titled `title`, or with
    /// `None` push to the one it already has. The reply is
    /// [`ServerMsg::Notice`] or [`ServerMsg::Error`].
    OpenPr {
        pane: PaneId,
        title: Option<String>,
    },
    /// Ask what a pane's pull request's checks and reviewers complain about.
    /// The reply is [`ServerMsg::PrFeedback`] or [`ServerMsg::Error`].
    PrFeedback {
        pane: PaneId,
    },
    /// Ask what a pane's agent did since its latest prompt. The reply is
    /// [`ServerMsg::CatchUp`] or [`ServerMsg::Error`].
    CatchUp {
        pane: PaneId,
    },
    /// Close the pane and delete its worktree and branch once its pull request
    /// is merged and nothing would be lost. The reply is
    /// [`ServerMsg::Notice`] or [`ServerMsg::Error`].
    CleanUpPr {
        pane: PaneId,
    },
    /// Block until the pane reaches one of the `until` states; the reply is
    /// [`ServerMsg::Waited`]. With `change`, the pane must first leave the
    /// state it was in when the wait began.
    Wait {
        pane: PaneId,
        until: Vec<WaitFor>,
        change: bool,
    },
    /// Ask for the pane's screen as plain text, optionally with its history.
    Capture {
        pane: PaneId,
        scrollback: bool,
    },
    /// Create a workspace; the reply is [`ServerMsg::WorkspaceCreated`].
    CreateWorkspace {
        name: Option<String>,
        cwd: Option<String>,
    },
    RenameWorkspace {
        workspace: WorkspaceId,
        name: String,
    },
    /// Close the workspace and every pane in it. The last one cannot be closed.
    CloseWorkspace {
        workspace: WorkspaceId,
    },
    /// Stop the daemon and every pane.
    Shutdown,
    /// Give a pane a new display name (trimmed; empty is refused).
    RenamePane {
        pane: PaneId,
        name: String,
    },
    /// Turn the phone view web page on or off; the reply is
    /// [`ServerMsg::Web`].
    SetWeb {
        enabled: bool,
    },
    /// Mint a pairing code for a new phone; the reply is [`ServerMsg::Web`].
    /// `reply` says whether the paired device may answer panes.
    WebPair {
        reply: bool,
    },
    /// Drop the pending pairing code; the reply is [`ServerMsg::Web`].
    WebCancelPair,
    /// Revoke one paired device, or every device when `id` is `None`; the
    /// reply is [`ServerMsg::Web`].
    WebRevoke {
        id: Option<String>,
    },
    /// Ask for the open GitHub issues of the repository containing `cwd`. The
    /// reply is [`ServerMsg::Issues`] or [`ServerMsg::Error`].
    ListIssues {
        cwd: Option<String>,
    },
    /// Ask what is known locally about `cwd`; the reply is
    /// [`ServerMsg::RepoInfo`].
    RepoInfo {
        cwd: String,
    },
    /// Ask GitHub about the repository containing `cwd`; the reply is
    /// [`ServerMsg::GithubInfo`]. Apart from [`ClientMsg::RepoInfo`] so a slow
    /// network doesn't hold back the local answer.
    GithubInfo {
        cwd: String,
    },
    /// Move `pane` to the place of `to`, a pane of the same workspace; those
    /// in between shift by one. Each pane that moved gets a
    /// [`ServerMsg::PaneUpdated`].
    MovePane {
        pane: PaneId,
        to: PaneId,
    },
    /// Move `workspace` to the place of `to`; those in between shift by one.
    /// Each workspace that moved gets a [`ServerMsg::WorkspaceUpdated`].
    MoveWorkspace {
        workspace: WorkspaceId,
        to: WorkspaceId,
    },
    /// Mouse input that answers nothing (movement, drags, the wheel,
    /// releases): it reaches the program but leaves the pane's state alone.
    Pointer {
        pane: PaneId,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    /// The user looked at the pane. One that only finished its turn stops
    /// waiting; one that asks something keeps waiting.
    Seen {
        pane: PaneId,
    },
    /// Pin the pane to the top of its workspace, or unpin it. A change gets a
    /// [`ServerMsg::PaneUpdated`].
    PinPane {
        pane: PaneId,
        pinned: bool,
    },
}

/// Whether the daemon is serving the phone view, and where.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebStatus {
    pub enabled: bool,
    /// The base address of the page (no credential), while it is being served.
    pub url: Option<String>,
    /// Another address that also works, such as the LAN one when `url` is the
    /// Tailscale one.
    pub alt_url: Option<String>,
    /// Why the page could not be served.
    pub error: Option<String>,
    /// The pairing code waiting to be scanned, if any.
    pub pair: Option<WebPairCode>,
    /// The devices paired so far.
    pub devices: Vec<WebDevice>,
    /// Whether the `[web] reply` switch is on.
    pub reply: bool,
}

/// A pairing code that has been minted and not yet used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPairCode {
    /// The full pairing address, code included.
    pub url: String,
    /// The same on the other network, when there are two.
    pub alt_url: Option<String>,
    /// Whether the device that redeems it may reply.
    pub reply: bool,
    /// When it stops working, in Unix epoch milliseconds.
    pub expires_ms: u64,
}

/// A phone that has paired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebDevice {
    pub id: String,
    pub name: String,
    pub created_ms: u64,
    pub last_seen_ms: u64,
    pub reply: bool,
}

/// What happened while no client was attached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwayDigest {
    /// When the last client detached, Unix epoch ms.
    pub since: u64,
    pub away_ms: u64,
    /// Only the panes that something happened to.
    pub panes: Vec<AwayPane>,
}

/// What one pane did while no client was attached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwayPane {
    pub id: PaneId,
    /// Turns the agent finished.
    pub turns: u32,
    /// It is waiting for the user.
    pub waiting: bool,
    /// It exited while the user was away.
    pub exited: bool,
    /// Files its hooks reported changing, newest first, at most 8.
    pub files: Vec<String>,
    /// How many files changed, including those left out of `files`.
    pub files_total: u32,
    pub pr: Option<PrChange>,
}

/// A pull request's status before and after.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrChange {
    /// `None` if it wasn't known when the user left.
    pub before: Option<PrStatus>,
    pub after: PrStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerMsg {
    Welcome {
        server_version: String,
        panes: Vec<PaneInfo>,
        /// Agent profile names the server can spawn, in menu order.
        profiles: Vec<String>,
        workspaces: Vec<WorkspaceInfo>,
        /// Set only for the client that attaches after none was attached.
        away: Option<AwayDigest>,
    },
    Error {
        message: String,
    },
    /// Generic success reply for control requests.
    Ok,
    Spawned {
        pane: PaneId,
    },
    Panes(Vec<PaneInfo>),
    /// Full screen state at `seq`. The client resets its mirror to `size`
    /// and feeds `data` into it; later `Output` with `seq` greater applies.
    Snapshot {
        pane: PaneId,
        seq: u64,
        size: Size,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    /// Raw PTY output, in order.
    Output {
        pane: PaneId,
        seq: u64,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    PaneAdded(PaneInfo),
    PaneUpdated(PaneInfo),
    PaneRemoved {
        pane: PaneId,
    },
    /// Reply to [`ClientMsg::CreateWorkspace`].
    WorkspaceCreated {
        workspace: WorkspaceId,
    },
    WorkspaceAdded(WorkspaceInfo),
    WorkspaceUpdated(WorkspaceInfo),
    WorkspaceRemoved {
        workspace: WorkspaceId,
    },
    /// Success reply that carries something the user should be told.
    Notice {
        message: String,
    },
    /// Reply to [`ClientMsg::PrFeedback`].
    PrFeedback {
        pane: PaneId,
        feedback: PrFeedback,
    },
    /// Reply to [`ClientMsg::CatchUp`].
    CatchUp {
        pane: PaneId,
        catch_up: CatchUp,
    },
    /// Reply to [`ClientMsg::Update`]: the conflicts are left in the worktree.
    UpdateConflict {
        pane: PaneId,
        files: Vec<String>,
    },
    /// Reply to [`ClientMsg::Merge`]: nothing was merged.
    MergeConflict {
        pane: PaneId,
        files: Vec<String>,
    },
    /// Reply to [`ClientMsg::Diff`].
    Diff {
        pane: PaneId,
        text: String,
        /// The diff was too large and `text` holds only its beginning.
        truncated: bool,
    },
    /// Reply to [`ClientMsg::Wait`]: the pane as it was when the wait ended.
    Waited(PaneInfo),
    /// Reply to [`ClientMsg::Capture`].
    Captured {
        pane: PaneId,
        text: String,
    },
    /// Pushed to an attached client: a release newer than the daemon.
    UpdateAvailable {
        latest: String,
    },
    /// The phone view's status, pushed to attached clients and sent in reply
    /// to [`ClientMsg::SetWeb`].
    Web(WebStatus),
    /// Reply to [`ClientMsg::ListIssues`].
    Issues {
        issues: Vec<IssueSummary>,
    },
    /// Reply to [`ClientMsg::RepoInfo`], echoing its `cwd`.
    RepoInfo {
        cwd: String,
        info: RepoInfo,
    },
    /// Reply to [`ClientMsg::GithubInfo`], echoing its `cwd`.
    GithubInfo {
        cwd: String,
        status: GithubStatus,
    },
}

#[cfg(test)]
mod wait_tests {
    use super::*;

    #[test]
    fn wait_for_matches_states() {
        assert!(WaitFor::Working.matches(&AgentState::Working));
        assert!(WaitFor::Exited.matches(&AgentState::Exited { code: Some(1) }));
        assert!(WaitFor::Exited.matches(&AgentState::Exited { code: None }));
        assert!(!WaitFor::Idle.matches(&AgentState::Waiting));
        assert!(!WaitFor::Waiting.matches(&AgentState::Starting));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(checks: PrChecks, changes_requested: bool) -> PrStatus {
        PrStatus {
            state: PrState::Open,
            checks,
            changes_requested,
            approved: false,
        }
    }

    #[test]
    fn only_open_prs_have_trouble_and_failed_checks_win() {
        let both = status(PrChecks::Failing, true);
        assert_eq!(both.trouble(), Some(PrTrouble::ChecksFailed));
        assert_eq!(
            status(PrChecks::Pending, true).trouble(),
            Some(PrTrouble::ChangesRequested)
        );
        assert_eq!(status(PrChecks::Passing, false).trouble(), None);
        for state in [PrState::Merged, PrState::Closed] {
            assert_eq!(PrStatus { state, ..both }.trouble(), None);
        }
    }

    #[test]
    fn each_trouble_is_new_on_its_own_edge() {
        let failing = status(PrChecks::Failing, false);
        let changes = status(PrChecks::Passing, true);
        let both = status(PrChecks::Failing, true);
        assert_eq!(failing.new_trouble(None), Some(PrTrouble::ChecksFailed));
        assert_eq!(failing.new_trouble(Some(&failing)), None);
        assert_eq!(
            both.new_trouble(Some(&failing)),
            Some(PrTrouble::ChangesRequested)
        );
        assert_eq!(
            both.new_trouble(Some(&changes)),
            Some(PrTrouble::ChecksFailed)
        );
        assert_eq!(failing.new_trouble(Some(&both)), None);
    }

    #[test]
    fn a_pane_in_trouble_needs_attention_unless_its_agent_is_busy_or_gone() {
        let mut pane = PaneInfo {
            id: PaneId(1),
            workspace: WorkspaceId(1),
            name: "claude".into(),
            profile: "claude".into(),
            command: Vec::new(),
            cwd: None,
            state: AgentState::Idle,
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
        };
        assert!(!pane.needs_attention());
        pane.pr_status = Some(status(PrChecks::Failing, false));
        assert!(pane.needs_attention());
        pane.state = AgentState::Working;
        assert!(!pane.needs_attention());
        pane.state = AgentState::Exited { code: Some(0) };
        assert!(!pane.needs_attention());
        pane.state = AgentState::Waiting;
        pane.pr_status = None;
        assert!(pane.needs_attention());
    }

    #[test]
    fn token_usage_percent() {
        let usage = |context, window, used_percent| TokenUsage {
            context,
            window,
            used_percent,
            ..TokenUsage::default()
        };
        assert_eq!(usage(124_000, Some(200_000), None).percent(), Some(62));
        assert_eq!(usage(61_000, Some(1_000_000), Some(15)).percent(), Some(15));
        assert_eq!(usage(61_000, None, Some(85)).percent(), Some(85));
        assert_eq!(usage(61_000, None, None).percent(), None);
        assert_eq!(usage(61_000, Some(0), None).percent(), None);
    }

    /// The wire bytes of the messages that carry terminal data.
    #[test]
    fn terminal_data_encoding_is_stable() {
        // Each payload with its length prefix, a varint.
        let long = [&[0xc8, 0x01][..], &[0xab; 200]].concat();
        let cases = [
            (Vec::new(), vec![0x00]),
            (
                vec![0x00, 0x7f, 0x80, 0xff],
                vec![4, 0x00, 0x7f, 0x80, 0xff],
            ),
            (vec![0xab; 200], long),
        ];
        let pane = PaneId(1);
        let size = Size { rows: 24, cols: 80 };
        for (data, tail) in cases {
            let input = ClientMsg::Input {
                pane,
                data: data.clone(),
            };
            let pointer = ClientMsg::Pointer {
                pane,
                data: data.clone(),
            };
            let snapshot = ServerMsg::Snapshot {
                pane,
                seq: 300,
                size,
                data: data.clone(),
            };
            let output = ServerMsg::Output {
                pane,
                seq: 300,
                data,
            };
            let expect = |head: &[u8]| [head, &tail].concat();
            assert_eq!(postcard::to_stdvec(&input).unwrap(), expect(&[2, 1]));
            assert_eq!(postcard::to_stdvec(&pointer).unwrap(), expect(&[35, 1]));
            assert_eq!(
                postcard::to_stdvec(&snapshot).unwrap(),
                expect(&[5, 1, 0xac, 0x02, 24, 80])
            );
            assert_eq!(
                postcard::to_stdvec(&output).unwrap(),
                expect(&[6, 1, 0xac, 0x02])
            );
        }
    }
}
