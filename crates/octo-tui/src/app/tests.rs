//! Tests of `app`, one file per part. Helpers used by several live here.

mod board_mode;
mod digest;
mod input;
mod menu;
mod mouse;
mod navigator;
mod overview;
mod palette_mode;
mod panes;
mod phone_view;
mod previews;
mod pull_request;
mod reply;
mod reviewing;
mod scroll;
mod server;
mod sidebar;
mod spawning;
mod theme_pick;

use std::collections::HashMap;
use std::time::Instant;

use octo_client::Welcome;
use octo_protocol::{
    Activity, ActivityKind, AgentState, AwayDigest, CatchUp, CheckFailure, ClientMsg, DiffStat,
    FileTouch, GithubStatus, PaneId, PaneInfo, PaneSize, PrChecks, PrFeedback, PrState, PrStatus,
    PullRequest, RepoInfo, ServerMsg, Size, SpawnRequest, WebStatus, WorkspaceId, WorkspaceInfo,
};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use super::diff_view::{DiffSplit, DiffView};
use super::entry::{GROUP_HOLD_MS, PaneEntry, PulseKind};
use super::modes::{Action, MenuFor, Mode, NavRow, Pending, PromptFor, ReplyKind, SplitChoice};
use super::prefix::Prefix;
use super::reviewing::ENTER_DELAY;
use super::sidebar::{SidebarGroup, SidebarOrder};
use super::{App, PULSE_FRAMES, StateCounts};
use crate::commands::Command;
use crate::palette::{PaletteLine, PaletteRow};
use crate::review;
use crate::spawn::{Field, SpawnForm};
use crate::split::Dir;
use crate::theme::{NamedTheme, Theme};
use crate::toast::{Toast, ToastKind, Toasts};
use crate::view::Target;

fn info(id: u32, state: AgentState) -> PaneInfo {
    PaneInfo {
        id: PaneId(id),
        workspace: WorkspaceId(1),
        name: format!("p{id}"),
        profile: "shell".into(),
        command: vec!["claude".into()],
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

fn issue(number: u64) -> octo_protocol::IssueSummary {
    octo_protocol::IssueSummary {
        number,
        title: format!("issue {number}"),
        labels: Vec::new(),
        assignees: Vec::new(),
        updated: String::new(),
    }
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

/// The one spawn request in `actions`.
fn spawned(actions: Vec<Action>) -> SpawnRequest {
    match <[Action; 1]>::try_from(actions) {
        Ok([Action::Send(ClientMsg::Spawn(req))]) => req,
        other => panic!("expected spawn, got {other:?}"),
    }
}

fn fail(a: &mut App) {
    a.on_server(ServerMsg::Error {
        message: "not a git repository".into(),
    });
}

fn ids(a: &App) -> Vec<u32> {
    a.sidebar_order().iter().map(|p| p.0).collect()
}

fn pinned(id: u32, state: AgentState) -> PaneInfo {
    PaneInfo {
        pinned: true,
        ..info(id, state)
    }
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn update(a: &mut App, id: u32, state: AgentState) -> Vec<Action> {
    a.on_server(ServerMsg::PaneUpdated(info(id, state)));
    a.take_actions()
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

fn wheel(kind: MouseEventKind) -> MouseEvent {
    MouseEvent { kind, ..click() }
}

fn mouse_at(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        ..click()
    }
}

fn three() -> App {
    app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Idle),
        info(3, AgentState::Idle),
    ])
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

fn type_text(a: &mut App, text: &str) {
    for c in text.chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
}

fn diff_of(text: &str) -> ServerMsg {
    ServerMsg::Diff {
        pane: PaneId(1),
        text: text.into(),
        truncated: false,
    }
}

fn selected(a: &App) -> Option<PaneId> {
    match a.mode {
        Mode::Board { selected } => a.board_selected(selected),
        mode => panic!("not on the board: {mode:?}"),
    }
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

fn agent(id: u32, state: AgentState) -> PaneInfo {
    PaneInfo {
        command: vec!["claude".into()],
        ..info(id, state)
    }
}
