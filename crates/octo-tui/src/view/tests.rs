//! Tests of `view`, one file per part. Helpers used by several live here.

mod board_view;
mod dialogs;
mod diff_panel;
mod digest;
mod draw;
mod help_screen;
mod hit;
mod layout;
mod navigator;
mod overview;
mod palette_menu;
mod pane;
mod phone_view;
mod prefix_menu;
mod previews;
mod rail;
mod sidebar;
mod spawn_dialog;
mod text;
mod theme_menu;
mod toasts;
mod welcome;
mod workspace_bar;

use std::time::Instant;

use octo_client::Welcome;
use octo_protocol::{
    ActivityKind, AgentState, CatchUp, DiffStat, GithubStatus, PaneId, PaneInfo, PrChecks, PrState,
    PrStatus, RepoInfo, ServerMsg, Size, WebStatus, WorkspaceId,
};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use ratatui::text::{Line, Span};

use super::diff_panel::{FileRow, diff_areas, file_rows};
use super::draw;
use super::help_screen::help_bounds;
use super::hit::{Target, hit};
use super::labels::{SPINNER, sidebar_glyph, state_glyph};
use super::layout::{RAIL_WIDTH, divider_areas, layout, tile_areas};
use super::overview::{draw_card, overview_area, overview_cols, overview_grid};
use super::pane::{EXIT_CARD_MIN, exit_card_lines};
use super::rail::{RailRow, rail_rows};
use super::sidebar::{
    SidebarRow, change_spans, grouped_entry, ratio_blocks, sidebar_block, sidebar_entry,
    sidebar_heading, sidebar_line2, sidebar_rows, summary_area,
};
use super::text::{now_ms, truncate, truncate_start, width};
use super::theme_menu::{theme_area, theme_rows};
use super::toasts::toast_areas;
use super::welcome::{TAGLINE, launch_line, launch_problem};
use super::workspace_bar::bar_entries;
use crate::app::{
    Action, App, CatchUpView, Launch, MenuFor, Mode, NavRow, PaneEntry, Pending, PrPreview, Prefix,
    PromptFor, SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH, SidebarGroup, SidebarOrder,
};
use crate::board::Column;
use crate::palette::PaletteRow;
use crate::review::Comment;
use crate::spawn::{Field, SpawnForm};
use crate::split::Dir;
use crate::summary;
use crate::theme::{NamedTheme, Theme};
use crate::toast::{Toast, ToastKind};

/// An app with one pane that has a worktree.
fn stat(insertions: u32, deletions: u32) -> DiffStat {
    DiffStat {
        files: 1,
        insertions,
        deletions,
    }
}

fn worktree_app(state: AgentState, insertions: u32) -> App {
    App::new(
        Welcome {
            server_version: env!("CARGO_PKG_VERSION").into(),
            workspaces: vec![octo_protocol::WorkspaceInfo {
                id: octo_protocol::WorkspaceId(1),
                name: "main".into(),
                cwd: None,
                order: 1,
            }],
            panes: vec![PaneInfo {
                id: PaneId(1),
                workspace: octo_protocol::WorkspaceId(1),
                name: "claude".into(),
                profile: "claude".into(),
                command: vec!["claude".into()],
                cwd: None,
                state,
                title: None,
                branch: Some("octo/x".into()),
                changes: Some(DiffStat {
                    files: 1,
                    insertions,
                    deletions: 3,
                }),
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
            }],
            profiles: vec!["claude".into()],
            away: None,
        },
        None,
        Prefix::default(),
        true,
    )
}

fn render(app: &App) -> String {
    let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    term.backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect()
}

fn screen(app: &App, width: u16, height: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    (0..height).map(|y| row_text(&term, y) + "\n").collect()
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn command(app: &mut App, c: char) {
    app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
    app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
}

fn two_agent_app() -> App {
    let mut app = worktree_app(AgentState::Idle, 1);
    let mut second = app.panes[0].info.clone();
    second.id = PaneId(2);
    second.name = "shell".into();
    app.on_server(ServerMsg::PaneAdded(second));
    app
}

fn base(behind: u32, conflicts: &[&str]) -> Option<octo_protocol::BaseStatus> {
    Some(octo_protocol::BaseStatus {
        branch: "main".into(),
        behind,
        conflicts: conflicts.iter().map(|f| (*f).to_owned()).collect(),
    })
}

fn overlap(pane: u32, files: &[&str]) -> octo_protocol::Overlap {
    octo_protocol::Overlap {
        pane: PaneId(pane),
        files: files.iter().map(|f| (*f).to_owned()).collect(),
        total: files.len() as u32,
    }
}

fn pull_request(number: u64) -> Option<octo_protocol::PullRequest> {
    Some(octo_protocol::PullRequest {
        number,
        url: format!("https://github.com/o/r/pull/{number}"),
        branch: "octo/x".into(),
    })
}

fn pr_status(state: PrState, checks: PrChecks, changes: bool) -> Option<PrStatus> {
    Some(PrStatus {
        state,
        checks,
        changes_requested: changes,
        approved: false,
    })
}

fn set_activity(app: &mut App, kind: octo_protocol::ActivityKind, text: &str) {
    let mut info = app.panes[0].info.clone();
    info.activity = Some(octo_protocol::Activity {
        kind,
        text: text.into(),
    });
    app.on_server(ServerMsg::PaneUpdated(info));
}

fn set_todos(app: &mut App, done: u16, total: u16) {
    let mut info = app.panes[0].info.clone();
    info.todos = Some(octo_protocol::TodoProgress {
        done,
        total,
        current: Some("Writing tests".into()),
    });
    app.on_server(ServerMsg::PaneUpdated(info));
}

fn set_subagents(app: &mut App, n: u32) {
    app.panes[0].info.subagents = (0..n)
        .map(|i| octo_protocol::Subagent {
            id: format!("toolu_{i}"),
            kind: "Explore".into(),
            text: format!("task {i}"),
            since: 0,
        })
        .collect();
}

fn buffer(app: &App) -> Buffer {
    let mut term = Terminal::new(TestBackend::new(110, 24)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    term.backend().buffer().clone()
}

fn drawn(app: &App) -> Terminal<TestBackend> {
    let mut term = Terminal::new(TestBackend::new(110, 20)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    term
}

fn usage(percent: u8) -> Option<octo_protocol::TokenUsage> {
    Some(octo_protocol::TokenUsage {
        context: 0,
        window: None,
        input: 100_000,
        output: 20_000,
        used_percent: Some(percent),
    })
}

/// An app with `n` idle panes named agent-1…
fn many(n: u32) -> App {
    let panes = (1..=n)
        .map(|i| PaneInfo {
            id: PaneId(i),
            workspace: octo_protocol::WorkspaceId(1),
            name: format!("agent-{i}"),
            profile: "shell".into(),
            command: vec!["claude".into()],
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
        })
        .collect();
    App::new(
        Welcome {
            server_version: env!("CARGO_PKG_VERSION").into(),
            workspaces: vec![octo_protocol::WorkspaceInfo {
                id: octo_protocol::WorkspaceId(1),
                name: "main".into(),
                cwd: None,
                order: 1,
            }],
            panes,
            profiles: vec![],
            away: None,
        },
        None,
        Prefix::default(),
        true,
    )
}

/// `many(n)` with panes 1.. in workspace 1 and a second workspace `two`.
fn with_bar() -> App {
    let mut app = many(2);
    app.on_server(octo_protocol::ServerMsg::WorkspaceAdded(
        octo_protocol::WorkspaceInfo {
            id: WorkspaceId(2),
            name: "two".into(),
            cwd: None,
            order: 2,
        },
    ));
    app
}

fn row_text(term: &Terminal<TestBackend>, y: u16) -> String {
    let buf = term.backend().buffer();
    (0..buf.area.width)
        .map(|x| buf[(x, y)].symbol().to_owned())
        .collect()
}

fn pulsing(theme: Theme) -> App {
    let mut app = worktree_app(AgentState::Working, 1);
    app.saved_theme = theme;
    let mut info = app.panes[0].info.clone();
    info.state = AgentState::Waiting;
    app.on_server(ServerMsg::PaneUpdated(info));
    app
}

/// The rail's rows and their `y` in `height` rows.
fn rail(app: &App, height: u16) -> Vec<(RailRow, u16)> {
    rail_rows(app, Rect::new(0, 0, 4, height))
        .into_iter()
        .map(|(row, r)| (row, r.y))
        .collect()
}

/// The app drawn 50 columns wide, so with the rail.
fn narrow(app: &App, height: u16) -> Terminal<TestBackend> {
    assert_eq!(app.frame, 0, "the spinner is compared by its first frame");
    let mut term = Terminal::new(TestBackend::new(50, height)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    term
}

/// Pane 2 waiting in a worktree, pane 3 working and pane 1, focused, idle.
fn grouped() -> App {
    let mut app = many(3);
    app.panes[1].info.state = AgentState::Waiting;
    app.panes[1].info.branch = Some("fix".into());
    app.panes[2].info.state = AgentState::Working;
    app.sidebar_order = SidebarOrder::Attention;
    app.tick();
    app
}

/// [`grouped`] with two sub-agents under pane 3.
fn with_subagents() -> App {
    let mut app = grouped();
    app.panes[2].info.subagents = ["find hooks", "read docs"]
        .into_iter()
        .map(|text| octo_protocol::Subagent {
            id: text.into(),
            kind: "Explore".into(),
            text: text.into(),
            since: 0,
        })
        .collect();
    app
}
