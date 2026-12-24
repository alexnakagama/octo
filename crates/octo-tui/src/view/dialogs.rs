//! What dialogs share, menus, and the confirmation and input dialogs.

use octo_protocol::{AgentState, PaneInfo, PrState};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, ListState, Padding, Paragraph};

use super::labels::display_name;
use super::layout::layout;
use super::sidebar::{SidebarRow, sidebar_block, sidebar_rows};
use super::text::{truncate, truncate_start, width};
use super::workspace_bar::bar_entries;
use crate::app::{App, MenuFor, Mode, Pending, PromptFor};
use crate::theme::Theme;

/// The most columns a name or branch takes in the confirm dialog.
const CONFIRM_WIDTH: usize = 48;
/// The most conflicted files the confirm dialog names.
const CONFIRM_FILES: usize = 3;

/// The name being typed, and what to call its dialog.
pub(super) fn rename_target(app: &App) -> Option<(PromptFor, &'static str)> {
    match app.mode {
        Mode::Prompt(what @ PromptFor::Rename(_)) => Some((what, "rename workspace")),
        Mode::Prompt(what @ PromptFor::RenamePane(_)) => Some((what, "rename agent")),
        _ => None,
    }
}

/// Whether the bar or the sidebar shows the entry being renamed. When neither
/// can, a dialog asks for the name instead.
pub(super) fn renames_in_place(app: &App, screen: Rect, what: PromptFor) -> bool {
    let areas = layout(screen, app.sidebar_cols(), app.show_bar());
    match what {
        PromptFor::Rename(workspace) => areas
            .bar
            .is_some_and(|bar| bar_entries(app, bar).iter().any(|e| e.0 == workspace)),
        PromptFor::RenamePane(pane) => areas.sidebar.is_some_and(|sidebar| {
            let inner = sidebar_block().inner(sidebar);
            sidebar_rows(app, inner)
                .iter()
                .any(|r| r.0 == SidebarRow::Pane(pane))
        }),
        PromptFor::Comment | PromptFor::PullRequest(_) => false,
    }
}

/// A centered box with one line of input above its keys.
pub(super) fn draw_input_dialog(
    f: &mut Frame,
    theme: &Theme,
    title: &str,
    input: &str,
    keys: Vec<Span<'static>>,
) {
    let mut screen = f.area();
    screen.height = screen.height.saturating_sub(1);
    let columns = 60.min(screen.width);
    let height = 5.min(screen.height);
    let area = Rect::new(
        screen.x + (screen.width - columns) / 2,
        screen.y + (screen.height - height) / 2,
        columns,
        height,
    );
    let block = overlay_block(theme)
        .title(format!(" {title} "))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    let room = usize::from(inner.width).saturating_sub(1);
    let input = Line::from(format!("{}▏", truncate_start(input, room)));
    f.render_widget(
        Paragraph::new(vec![input, Line::default(), keys.into()]),
        inner,
    );
}

/// Where the menu for `on` goes: below a workspace's bar entry or the pointer,
/// moved as needed to fit the screen. `None` when the bar entry isn't on screen.
pub(super) fn menu_area(app: &App, screen: Rect, on: MenuFor) -> Option<Rect> {
    let (x, y) = match on {
        MenuFor::Workspace(workspace) => {
            let bar = layout(screen, app.sidebar_cols(), app.show_bar()).bar?;
            let (_, entry) = bar_entries(app, bar)
                .into_iter()
                .find(|(id, _)| *id == workspace)?;
            (entry.x, bar.y + 1)
        }
        MenuFor::Pane { col, row, .. } => (col, row.saturating_add(1)),
    };
    let items = app.menu_items(on);
    let width = items.iter().map(|s| s.chars().count()).max().unwrap_or(0) as u16 + 4;
    let height = items.len() as u16 + 2;
    let x = x.min(screen.right().saturating_sub(width));
    let y = y.min(screen.bottom().saturating_sub(height));
    Some(Rect::new(x, y, width, height).intersection(screen))
}

/// The frame every overlay is drawn in.
pub(super) fn overlay_block(theme: &Theme) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .style(Style::default().fg(theme.text).bg(theme.base))
        .border_style(Style::default().fg(theme.accent))
}

/// The selected row of a menu.
pub(super) fn menu_highlight(theme: &Theme) -> Style {
    Style::default().bg(theme.accent).fg(theme.on_accent).bold()
}

pub(super) fn draw_menu(f: &mut Frame, app: &App, on: MenuFor, selected: usize) {
    let Some(area) = menu_area(app, f.area(), on) else {
        return;
    };
    let items: Vec<ListItem> = app
        .menu_items(on)
        .iter()
        .map(|s| ListItem::new(format!(" {s}")))
        .collect();
    let list = List::new(items)
        .block(overlay_block(&app.theme()))
        .highlight_style(menu_highlight(&app.theme()));
    let mut state = ListState::default().with_selected(Some(selected));
    f.render_widget(Clear, area);
    f.render_stateful_widget(list, area, &mut state);
}

/// What the confirm dialog says about a pending action.
pub struct ConfirmText {
    title: String,
    /// What it affects, then what happens.
    lines: Vec<String>,
    /// What `y` does.
    pub verb: &'static str,
    color: Color,
}

pub fn confirm_text(app: &App, pending: Pending) -> ConfirmText {
    let theme = app.theme();
    let info = app
        .panes
        .iter()
        .map(|p| &p.info)
        .find(|i| Some(i.id) == pending.pane());
    let name = info.map_or_else(|| "this agent".to_owned(), display_name);
    let branch = info
        .and_then(|i| i.branch.as_deref())
        .unwrap_or("this worktree");
    let stats = info
        .and_then(|i| i.changes)
        .map(|c| format!("  +{} −{}", c.insertions, c.deletions))
        .unwrap_or_default();
    // The branch is cut from the front, so that its end and the stats show.
    let branch_line = format!(
        "{}{stats}",
        truncate_start(branch, CONFIRM_WIDTH.saturating_sub(width(&stats)))
    );
    let base = info.and_then(|i| i.base.as_ref());
    let base_name = base.map_or("base", |b| b.branch.as_str());
    let (title, mut lines, verb, color) = match pending {
        Pending::Merge(_) => (
            "merge branch".to_owned(),
            vec![
                branch_line,
                "Squash-merged into its base branch;".to_owned(),
                "then the agent is closed.".to_owned(),
            ],
            "merge",
            theme.accent,
        ),
        Pending::Discard(_) => (
            "discard worktree".to_owned(),
            vec![
                branch_line,
                "Deletes the branch and any".to_owned(),
                "uncommitted work.".to_owned(),
            ],
            "discard",
            theme.error,
        ),
        Pending::CleanUpPr(_) => {
            let number = info.and_then(|i| i.pr.as_ref()).map(|pr| pr.number);
            (
                "clean up merged PR".to_owned(),
                vec![
                    branch_line,
                    number.map_or_else(
                        || "The PR is merged.".to_owned(),
                        |n| format!("PR #{n} is merged."),
                    ),
                    "Deletes the worktree and branch,".to_owned(),
                    "then closes the agent.".to_owned(),
                ],
                "clean up",
                theme.accent,
            )
        }
        Pending::Update(_) => (
            format!("update from {}", truncate_start(base_name, CONFIRM_WIDTH)),
            vec![
                branch_line,
                "Merging it would conflict;".to_owned(),
                "resolve that in the worktree.".to_owned(),
            ],
            "update",
            theme.accent,
        ),
        Pending::Resolve(_) => {
            let files = base.map_or(&[][..], |b| &b.conflicts);
            let mut lines = vec![branch_line];
            lines.extend(
                files
                    .iter()
                    .take(CONFIRM_FILES)
                    .map(|f| truncate_start(f, CONFIRM_WIDTH)),
            );
            if files.len() > CONFIRM_FILES {
                lines.push(format!("and {} more", files.len() - CONFIRM_FILES));
            }
            (
                "send conflicts to agent".to_owned(),
                lines,
                "send",
                theme.warn,
            )
        }
        Pending::ClosePane(_) => (
            "close agent".to_owned(),
            vec![
                truncate(&name, CONFIRM_WIDTH),
                "The agent is stopped.".to_owned(),
            ],
            "close",
            theme.warn,
        ),
        Pending::CloseWorkspace(id) => {
            let name = app
                .workspaces
                .iter()
                .find(|w| w.id == id)
                .map_or("this workspace", |w| w.name.as_str());
            (
                "close workspace".to_owned(),
                vec![
                    truncate(name, CONFIRM_WIDTH),
                    "Its agents are killed.".to_owned(),
                ],
                "close",
                theme.error,
            )
        }
        Pending::Quit => (
            "quit octo".to_owned(),
            vec!["Every agent is stopped.".to_owned()],
            "quit",
            theme.error,
        ),
    };
    // All of these close the agent, and its drafts go with it.
    if let Pending::Merge(pane) | Pending::Discard(pane) | Pending::CleanUpPr(pane) = pending {
        let open = |i: &&PaneInfo| i.pr_status.is_none_or(|s| s.state == PrState::Open);
        if !matches!(pending, Pending::CleanUpPr(_))
            && let Some(pr) = info.filter(open).and_then(|i| i.pr.as_ref())
        {
            lines.push(format!("PR #{} stays open on GitHub.", pr.number));
        }
        match app.drafts.get(&pane).map_or(0, Vec::len) {
            0 => {}
            1 => lines.push("1 unsent comment will be lost".to_owned()),
            n => lines.push(format!("{n} unsent comments will be lost")),
        }
    }
    if info.is_some_and(|i| i.state == AgentState::Working) {
        lines.insert(0, "The agent is working.".to_owned());
    }
    ConfirmText {
        title,
        lines,
        verb,
        color,
    }
}

/// `y <verb>  esc cancel`, for the dialog and the status line.
pub fn confirm_keys(app: &App, verb: &'static str) -> Vec<Span<'static>> {
    let key = Style::default().fg(app.theme().accent).bold();
    vec![
        Span::styled("y", key),
        Span::raw(format!(" {verb}  ")),
        Span::styled("esc", key),
        Span::raw(" cancel"),
    ]
}

pub(super) fn draw_confirm(f: &mut Frame, app: &App, pending: Pending) {
    let text = confirm_text(app, pending);
    // Above the status line, which names the keys even if this is cut short.
    let mut screen = f.area();
    screen.height = screen.height.saturating_sub(1);

    let rows = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    let keys = Line::from(confirm_keys(app, text.verb));
    let content = text
        .lines
        .iter()
        .map(|l| width(l))
        .max()
        .unwrap_or(0)
        .max(width(&text.title))
        .max(keys.width());
    // A border and a space on each side.
    let columns = rows(content).saturating_add(4).min(screen.width);
    let height = rows(text.lines.len()).saturating_add(4).min(screen.height);
    let area = Rect::new(
        screen.x + (screen.width - columns) / 2,
        screen.y + (screen.height - height) / 2,
        columns,
        height,
    );
    let theme = app.theme();
    let block = overlay_block(&theme)
        .border_style(Style::default().fg(text.color))
        .title(format!(" {} ", text.title))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);

    // The keys keep the last row; the blank line above them gives first.
    let body = Rect {
        height: inner.height.saturating_sub(1),
        ..inner
    };
    let lines: Vec<Line> = text.lines.into_iter().map(Line::from).collect();
    f.render_widget(Paragraph::new(lines), body);
    let last = Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1);
    f.render_widget(Paragraph::new(keys), last.intersection(inner));
}
