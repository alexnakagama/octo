//! Layout and drawing. Reads [`App`]; never mutates it.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::time::Instant;

use octo_protocol::{
    ActivityKind, AgentState, DiffStat, GithubStatus, PaneId, PaneInfo, PrChecks, PrState,
    PrTrouble, Size, WorkspaceId,
};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Padding, Paragraph,
};

use crate::age::age_label;
use crate::app::{
    App, DiffView, FLASH_FOR, MenuFor, Mode, NavRow, PaneEntry, Pending, Prefix, PromptFor,
    ReplyKind, SIDEBAR_MAX, SIDEBAR_WIDTH, SidebarGroup, SidebarOrder, SplitChoice,
};
use crate::board::{self, Column};
use crate::cards::{self, Grid};
use crate::catch_up;
use crate::commands::{Command, Entry, GROUPS, Group};
use crate::diff;
use crate::files;
use crate::help;
use crate::logo;
use crate::palette::{PaletteLine, PaletteRow};
use crate::phone;
use crate::review::{self, Comment};
use crate::spawn::{Field, SpawnForm, suggest_name};
use crate::split::{Dir, Divider, MIN_TILE};
use crate::status;
use crate::subagents;
use crate::summary;
use crate::theme::Theme;
use crate::toast::{Toast, ToastKind};
use crate::todo;
use crate::usage;
use crate::widget::{Matches, TermView};

/// Below this total width the sidebar shrinks to the rail to leave room for the
/// pane.
const MIN_WIDTH_FOR_SIDEBAR: u16 = SIDEBAR_WIDTH + MIN_MAIN_WIDTH;
/// What a wider sidebar always leaves for the panes.
const MIN_MAIN_WIDTH: u16 = 40;
const RAIL_WIDTH: u16 = 5;
/// Below this total width there is no rail either.
const MIN_WIDTH_FOR_RAIL: u16 = RAIL_WIDTH + 40;
/// Widest the welcome screen's new agent form gets.
const WELCOME_COLUMNS: u16 = 60;
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

const TAGLINE: &str = "many arms, one terminal";
/// The most columns a name or branch takes in the confirm dialog.
const CONFIRM_WIDTH: usize = 48;
/// The most conflicted files the confirm dialog names.
const CONFIRM_FILES: usize = 3;

pub struct Areas {
    /// The workspace bar, when there is more than one workspace.
    pub bar: Option<Rect>,
    pub sidebar: Option<Rect>,
    /// The slim sidebar, drawn instead of `sidebar`, never along with it.
    pub rail: Option<Rect>,
    /// Where the tiles go.
    pub main: Rect,
    pub status: Rect,
}

impl Areas {
    /// The size of one pane when it fills `main` (header excluded): what new
    /// panes start with.
    pub fn term_size(&self) -> Size {
        Size::clamped(self.main.height.saturating_sub(1), self.main.width)
    }
}

/// `sidebar` is the width the full sidebar was given, or `None` for the rail.
pub fn layout(area: Rect, sidebar: Option<u16>, show_bar: bool) -> Areas {
    let bar_height = u16::from(show_bar && area.height > 2);
    let [bar, main, status] = Layout::vertical([
        Constraint::Length(bar_height),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(area);
    let split = |width: u16| -> [Rect; 2] {
        Layout::horizontal([Constraint::Length(width), Constraint::Min(1)]).areas(main)
    };
    let wanted = sidebar.filter(|_| main.width >= MIN_WIDTH_FOR_SIDEBAR);
    let (mut sidebar, mut rail, mut pane) = (None, None, main);
    if let Some(width) = wanted {
        let [s, p] = split(width.min(main.width - MIN_MAIN_WIDTH));
        (sidebar, pane) = (Some(s), p);
    } else if main.width >= MIN_WIDTH_FOR_RAIL {
        let [r, p] = split(RAIL_WIDTH);
        (rail, pane) = (Some(r), p);
    }
    Areas {
        bar: (bar_height > 0).then_some(bar),
        sidebar,
        rail,
        main: pane,
        status,
    }
}

/// The split layout in `main`, or `None` when only the focused pane is drawn:
/// zoomed, no tree, or too small to split (the tree comes back with room).
fn split_tiles(app: &App, main: Rect) -> Option<Vec<(PaneId, Rect)>> {
    if app.zoomed {
        return None;
    }
    let all = app.splits.as_ref()?.areas(main);
    all.iter()
        .all(|(_, r)| r.width >= MIN_TILE.0 && r.height >= MIN_TILE.1)
        .then_some(all)
}

/// The draggable dividers on screen in `main`.
pub fn divider_areas(app: &App, main: Rect) -> Vec<Divider> {
    match (split_tiles(app, main), &app.splits) {
        (Some(_), Some(tree)) => tree.dividers(main),
        _ => Vec::new(),
    }
}

/// What the divider at `rect` shows on row `y`, and whether it marks the
/// focused tile: a half block on that tile's side.
fn divider_cell(rect: Rect, y: u16, focused: Option<Rect>) -> (&'static str, bool) {
    match focused.filter(|t| (t.top()..t.bottom()).contains(&y)) {
        Some(t) if t.right() == rect.left() => ("▌", true),
        Some(t) if t.left() == rect.right() => ("▐", true),
        _ => ("│", false),
    }
}

/// The panes to draw in `main`, each with its header row and terminal area.
pub fn tile_areas(app: &App, main: Rect) -> Vec<(PaneId, Rect, Rect)> {
    let Some(focus) = app.focused() else {
        return Vec::new();
    };
    let tiles = split_tiles(app, main).unwrap_or_else(|| vec![(focus, main)]);
    tiles
        .into_iter()
        .map(|(id, tile)| {
            let header = Rect::new(tile.x, tile.y, tile.width, tile.height.min(1));
            let term = Rect::new(
                tile.x,
                tile.y + header.height,
                tile.width,
                tile.height - header.height,
            );
            (id, header, term)
        })
        .collect()
}

/// What is under a mouse position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// An entry of the workspace bar.
    Workspace(WorkspaceId),
    Sidebar(PaneId),
    /// The right edge of the sidebar or the rail; `max` is the widest it can
    /// be dragged to on this screen.
    SidebarEdge {
        max: u16,
    },
    Header(PaneId),
    /// A pane's terminal area; `col`/`row` are relative to it.
    Term {
        pane: PaneId,
        col: u16,
        row: u16,
    },
    /// The divider between two side-by-side splits; `index` and `area` as in
    /// [`Divider`].
    Divider {
        index: usize,
        area: Rect,
    },
    /// The diff view drawn over the focused pane.
    Diff,
    /// A file in the diff's panel, indexing the files of the diff.
    DiffFile(usize),
    /// A card or list row of the overview, indexing [`App::overview_order`].
    OverviewRow(usize),
    /// Outside every card, or the list, while the overview is open.
    OverviewOutside,
    NavigatorRow(NavRow),
    /// Outside the navigator, while it is open.
    NavigatorOutside,
    /// A card of the workspace switcher.
    WorkspaceCard(WorkspaceId),
    /// An entry of the open menu, indexing [`App::menu_items`].
    MenuItem(usize),
    /// Outside the menu, while it is open.
    MenuOutside,
    /// A row of the theme picker, indexing [`Theme::presets`].
    ThemeRow(usize),
    /// Outside the theme picker, while it is open.
    ThemeOutside,
    PaletteRow(PaletteRow),
    /// Outside the palette, while it is open.
    PaletteOutside,
    /// Outside the help screen, while it is open.
    HelpOutside,
    /// Outside the file view, while it is open.
    FilesOutside,
    /// A card, or list row, of the board.
    BoardCard(PaneId),
    /// Above the status line but on no card, while the board is open.
    BoardOutside,
    /// A toast, indexing [`App::toasts`].
    Toast(usize),
}

/// What `draw` put at (`col`, `row`) on a `screen`-sized frame, from the same
/// layout helpers it uses.
pub fn hit(app: &App, screen: Rect, col: u16, row: u16) -> Option<Target> {
    let pos = ratatui::layout::Position::new(col, row);
    if let Mode::Overview { selected } = app.mode {
        if let Some(grid) = overview_grid(app, screen) {
            let card = grid.cards(selected).into_iter().find(|c| c.1.contains(pos));
            return Some(card.map_or(Target::OverviewOutside, |(i, _)| Target::OverviewRow(i)));
        }
        let area = overview_area(screen, app.overview_order().len());
        if !area.contains(pos) {
            return Some(Target::OverviewOutside);
        }
        let inner = Block::bordered().inner(area);
        return inner
            .contains(pos)
            .then(|| Target::OverviewRow(usize::from(row - inner.y)));
    }
    if let Mode::Navigator { selected } = app.mode {
        let rows = app.navigator_rows();
        let area = overview_area(screen, rows.len());
        if !area.contains(pos) {
            return Some(Target::NavigatorOutside);
        }
        let inner = Block::bordered().inner(area);
        if !inner.contains(pos) {
            return None;
        }
        let (_, offset) = navigator_scroll(&rows, selected, inner.height);
        return rows
            .get(offset + usize::from(row - inner.y))
            .map(|&r| Target::NavigatorRow(r));
    }
    if let Mode::WorkspaceCards { selected } = app.mode {
        let at = app.workspaces.iter().position(|w| w.id == selected);
        let cards = workspace_grid(app, screen)?.cards(at.unwrap_or(0));
        let (i, _) = cards.into_iter().find(|c| c.1.contains(pos))?;
        return app.workspaces.get(i).map(|w| Target::WorkspaceCard(w.id));
    }
    if let Mode::Menu { on, .. } = app.mode {
        let Some(area) = menu_area(app, screen, on) else {
            return Some(Target::MenuOutside);
        };
        if !area.contains(pos) {
            return Some(Target::MenuOutside);
        }
        let inner = Block::bordered().inner(area);
        return inner
            .contains(pos)
            .then(|| Target::MenuItem(usize::from(row - inner.y)));
    }
    if let Mode::ThemePick { selected } = app.mode {
        let area = theme_area(screen);
        if !area.contains(pos) {
            return Some(Target::ThemeOutside);
        }
        let inner = Block::bordered().inner(area);
        return inner.contains(pos).then(|| {
            Target::ThemeRow(theme_offset(selected, inner.height) + usize::from(row - inner.y))
        });
    }
    if let Mode::Board { selected } = app.mode {
        let area = board_area(app, screen);
        if !area.contains(pos) {
            return None;
        }
        let card = match board_cards(app, area, selected) {
            Some(cards) => cards
                .into_iter()
                .find_map(|(id, card)| card.contains(pos).then_some(id)),
            None => board_list(app, area, selected)
                .into_iter()
                .find_map(|(row, line)| match row {
                    BoardRow::Card(id) if line.contains(pos) => Some(id),
                    _ => None,
                }),
        };
        return Some(card.map_or(Target::BoardOutside, Target::BoardCard));
    }
    if let Mode::Files { .. } = app.mode {
        let area = files_area(screen, &app.file_rows());
        return (!area.contains(pos)).then_some(Target::FilesOutside);
    }
    if let Mode::Help { .. } = app.mode {
        return (!help_area(screen).contains(pos)).then_some(Target::HelpOutside);
    }
    if let Mode::Palette { selected } = app.mode {
        let area = palette_area(screen);
        if !area.contains(pos) {
            return Some(Target::PaletteOutside);
        }
        let (_, list) = palette_parts(area);
        if !list.contains(pos) {
            return None;
        }
        let lines = app.palette_lines();
        let (_, offset) = palette_scroll(&lines, selected, list.height);
        return match lines.get(offset + usize::from(row - list.y)) {
            Some(&PaletteLine::Row(r)) => Some(Target::PaletteRow(r)),
            _ => None,
        };
    }
    let areas = layout(screen, app.sidebar_cols(), app.show_bar());
    // Toasts are drawn over everything, so nothing under them can be hit.
    if app.mode == Mode::Normal
        && let Some((i, _)) = toast_areas(app, areas.main)
            .into_iter()
            .find(|(_, r)| r.contains(pos))
    {
        return Some(Target::Toast(i));
    }
    if let Some(bar) = areas.bar
        && bar.contains(pos)
    {
        return bar_entries(app, bar)
            .into_iter()
            .find(|(_, r)| r.contains(pos))
            .map(|(id, _)| Target::Workspace(id));
    }
    if screen.width >= MIN_WIDTH_FOR_SIDEBAR
        && let Some(side) = areas.sidebar.or(areas.rail)
        && side.contains(pos)
        && pos.x + 1 == side.right()
    {
        let max = SIDEBAR_MAX.min(screen.width - MIN_MAIN_WIDTH);
        return Some(Target::SidebarEdge { max });
    }
    if let Some(sidebar) = areas.sidebar {
        let inner = sidebar_block().inner(sidebar);
        if let Some((SidebarRow::Pane(id) | SidebarRow::Subagents(id), _)) =
            sidebar_rows(app, inner)
                .into_iter()
                .find(|(_, r)| r.contains(pos))
        {
            return Some(Target::Sidebar(id));
        }
    }
    if let Some(rail) = areas.rail {
        let inner = sidebar_block().inner(rail);
        if let Some((RailRow::Pane(id), _)) = rail_rows(app, inner)
            .into_iter()
            .find(|(_, r)| r.contains(pos))
        {
            return Some(Target::Sidebar(id));
        }
    }
    if let Some(d) = divider_areas(app, areas.main)
        .into_iter()
        .find(|d| d.rect.contains(pos))
    {
        return Some(Target::Divider {
            index: d.index,
            area: d.area,
        });
    }
    for (id, header, term) in tile_areas(app, areas.main) {
        if header.contains(pos) {
            return Some(Target::Header(id));
        }
        if term.contains(pos) {
            if app.focused() == Some(id)
                && let Some(diff) = &app.diff
            {
                let (panel, _) = diff_areas(app, diff, term);
                let rows = panel.map_or_else(Vec::new, |p| file_rows(diff, p));
                let file = rows.into_iter().find_map(|(row, rect)| match row {
                    FileRow::File(i) if rect.contains(pos) => Some(i),
                    _ => None,
                });
                return Some(file.map_or(Target::Diff, Target::DiffFile));
            }
            return Some(Target::Term {
                pane: id,
                col: col - term.x,
                row: row - term.y,
            });
        }
    }
    None
}

pub fn state_glyph(state: AgentState, frame: usize, theme: &Theme) -> (&'static str, Color) {
    match state {
        AgentState::Starting => ("◌", theme.starting),
        AgentState::Working => (SPINNER[frame % SPINNER.len()], theme.working),
        AgentState::Waiting => ("●", theme.waiting),
        AgentState::Idle => ("○", theme.idle),
        AgentState::Exited { code: Some(0) } => ("✓", theme.ok),
        AgentState::Exited { .. } => ("✗", theme.error),
    }
}

/// An agent's glyph in the sidebar and on the board: [`state_glyph`], but one
/// that needs the user shows why. An unknown reason keeps the plain ball.
fn sidebar_glyph(app: &App, info: &PaneInfo) -> (&'static str, Color) {
    let theme = app.theme();
    if info.state == AgentState::Waiting {
        match info.activity.as_ref().map(|a| a.kind) {
            Some(ActivityKind::Permission) => return ("!", theme.waiting),
            Some(ActivityKind::Question) => return ("?", theme.waiting),
            _ => {}
        }
    } else if info.needs_attention() {
        // Not waiting, so its pull request is in trouble.
        return ("⇡", pr_color(info, &theme));
    }
    state_glyph(info.state, app.frame, &theme)
}

/// How a pane that just changed state is lit: a fading background, or, in a
/// theme whose colors can't be blended, a blink for its glyph.
fn pulse_style(app: &App, entry: &PaneEntry) -> Style {
    let (Some((kind, amount)), Some(pulse)) = (entry.pulse_amount(app.frame), entry.pulse) else {
        return Style::default();
    };
    let theme = app.theme();
    match theme.tint(theme.pulse_color(kind), amount) {
        Some(bg) => Style::default().bg(bg),
        None if (app.frame.wrapping_sub(pulse.start) / 3).is_multiple_of(2) => {
            Style::default().add_modifier(Modifier::REVERSED)
        }
        None => Style::default(),
    }
}

/// The part of [`pulse_style`] that goes on the state glyph alone.
fn glyph_pulse(app: &App, entry: &PaneEntry) -> Style {
    Style {
        bg: None,
        ..pulse_style(app, entry)
    }
}

/// The icon of the pane's agent profile and the space after it.
fn profile_icon(app: &App, info: &PaneInfo) -> Option<Span<'static>> {
    let (glyph, color) = app.icons.for_profile(&info.profile, &app.theme())?;
    Some(Span::styled(
        format!("{glyph} "),
        Style::default().fg(color),
    ))
}

/// The pane's pull request as `#7` plus a mark for where it stands: `…` checks
/// pending, `✓` passing, `✗` failing, `±` changes requested, `merged`, `closed`.
pub fn pr_label(info: &PaneInfo) -> Option<String> {
    let number = info.pr.as_ref()?.number;
    let mark = match info.pr_status {
        None => "",
        Some(s) => match s.state {
            PrState::Merged => " merged",
            PrState::Closed => " closed",
            // Failed checks come first, as in `PrStatus::trouble`.
            PrState::Open if s.checks == PrChecks::Failing => "✗",
            PrState::Open if s.changes_requested => "±",
            PrState::Open => match s.checks {
                PrChecks::Pending => "…",
                PrChecks::Passing => "✓",
                PrChecks::None | PrChecks::Failing => "",
            },
        },
    };
    Some(format!("#{number}{mark}"))
}

/// The pane's pull request, else the issue it was started on, as `#7`.
fn pr_or_issue_label(info: &PaneInfo) -> Option<String> {
    pr_label(info).or_else(|| info.issue.map(|n| format!("#{n}")))
}

fn pr_color(info: &PaneInfo, theme: &Theme) -> Color {
    match info.pr_status {
        Some(s) if s.state == PrState::Open => match s.trouble() {
            Some(PrTrouble::ChecksFailed) => theme.error,
            Some(PrTrouble::ChangesRequested) => theme.waiting,
            None if s.checks == PrChecks::Passing => theme.ok,
            None => theme.muted,
        },
        _ => theme.muted,
    }
}

/// The terminal columns `s` takes.
pub fn width(s: &str) -> usize {
    Span::raw(s).width()
}

fn char_width(c: char) -> usize {
    width(c.encode_utf8(&mut [0; 4]))
}

/// `s` cut to at most `max` columns, ending in `…` if anything was dropped.
pub fn truncate(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut used = 1; // The ellipsis.
    let mut out: String = s
        .chars()
        .take_while(|&c| {
            used += char_width(c);
            used <= max
        })
        .collect();
    out.push('…');
    // A sequence can be wider than the sum of its characters.
    while width(&out) > max {
        out.pop();
        out.pop();
        out.push('…');
    }
    out
}

/// Like [`truncate`], but keeps the end of `s`.
pub fn truncate_start(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut used = 1;
    let kept: usize = s
        .chars()
        .rev()
        .take_while(|&c| {
            used += char_width(c);
            used <= max
        })
        .map(char::len_utf8)
        .sum();
    let mut tail = &s[s.len() - kept..];
    loop {
        let out = format!("…{tail}");
        if width(&out) <= max {
            return out;
        }
        let mut chars = tail.chars();
        chars.next();
        tail = chars.as_str();
    }
}

/// How long the pane has been in its state; empty when unknown.
fn state_age(info: &PaneInfo) -> String {
    if info.state_since == 0 {
        String::new()
    } else {
        age_label(info.state_since, octo_protocol::now_ms())
    }
}

/// The lines of the card shown over an exited pane: how it ended, how long it
/// ran, and the keys to restart or close it. `ran` is left out when the spawn
/// time is unknown; the close key is left out when `width` can't fit it.
fn exit_card_lines(
    info: &PaneInfo,
    now_ms: u64,
    prefix: &str,
    width: u16,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let code = match info.state {
        AgentState::Exited { code } => code,
        _ => return Vec::new(),
    };
    let head = match code {
        Some(0) => Line::from("✔ finished").style(Style::default().fg(theme.ok).bold()),
        Some(n) => {
            Line::from(format!("✘ exit code {n}")).style(Style::default().fg(theme.error).bold())
        }
        None => Line::from("✘ killed by signal").style(Style::default().fg(theme.error).bold()),
    };
    let mut times = Vec::new();
    if info.spawned_at != 0 && info.state_since >= info.spawned_at {
        let ran = (info.state_since - info.spawned_at) / 1000;
        times.push(format!("ran {}", age_label(1, 1 + ran * 1000)));
    }
    if info.state_since != 0 {
        times.push(format!(
            "exited {} ago",
            age_label(info.state_since, now_ms)
        ));
    }
    let mut lines = vec![head];
    if !times.is_empty() {
        lines.push(Line::from(times.join(" · ")).style(Style::default().fg(theme.text)));
    }
    // Only Claude's conversation is resumed for certain.
    let claude = info
        .command
        .first()
        .and_then(|c| c.rsplit('/').next())
        .is_some_and(|name| name == "claude");
    let (keys, short) = if claude {
        ("r resume · R fresh", "r resume · R new")
    } else {
        ("r restart", "r restart")
    };
    let mut hint = Line::from(format!("{keys} · {prefix} x close"));
    // The card's borders take two columns.
    if hint.width() + 2 > usize::from(width) {
        hint = Line::from(short);
    }
    lines.push(hint.style(Style::default().fg(theme.muted)));
    lines
}

/// Whether pane `id` has the exit card over it, at the size last asked for it;
/// the card's keys only act while it does.
pub fn shows_exit_card(app: &App, id: PaneId) -> bool {
    app.sent_size(id)
        .is_some_and(|size| exit_card_over(app, id, size.cols, size.rows))
}

/// An exited pane is covered unless its output is being read, or its terminal
/// area is too small for the card.
fn exit_card_over(app: &App, id: PaneId, width: u16, height: u16) -> bool {
    app.panes
        .iter()
        .find(|p| p.info.id == id)
        .is_some_and(|entry| {
            entry.info.state.is_exited()
                && app.selection.as_ref().is_none_or(|s| s.pane() != id)
                && !(app.focused() == Some(id) && app.search.is_some())
                && entry.mirror.scroll_offset() == 0
                && width >= EXIT_CARD_MIN.0
                && height >= EXIT_CARD_MIN.1
        })
}

pub fn draw(f: &mut Frame, app: &App) {
    let areas = layout(f.area(), app.sidebar_cols(), app.show_bar());
    if let Some(bar) = areas.bar {
        draw_bar(f, app, bar);
    }
    if let Some(sidebar) = areas.sidebar {
        draw_sidebar(f, app, sidebar);
    }
    if let Some(rail) = areas.rail {
        draw_rail(f, app, rail);
    }
    if app.workspace_empty() {
        draw_welcome(f, app, areas.main);
    }
    let mut focused = None;
    for (id, header, term) in tile_areas(app, areas.main) {
        if app.focused() == Some(id) {
            focused = Some(header.union(term));
        }
        draw_pane(f, app, id, header, term);
    }
    let theme = app.theme();
    for d in divider_areas(app, areas.main) {
        let col: Vec<Line> = d
            .rect
            .rows()
            .map(|row| {
                let (symbol, mark) = divider_cell(d.rect, row.y, focused);
                Line::from(symbol).fg(if mark { theme.accent } else { theme.border })
            })
            .collect();
        f.render_widget(
            Paragraph::new(col).style(Style::default().bg(theme.base)),
            d.rect,
        );
    }
    if fades_background(app, f.area()) {
        let above = Rect {
            height: areas.status.y.saturating_sub(f.area().y),
            ..f.area()
        };
        fade(f.buffer_mut(), above, &theme);
    }
    status::draw(f, app, areas.status);
    if app.mode == Mode::Prefix {
        draw_prefix_menu(f, app, areas.status);
    }
    if app.mode == Mode::Issues {
        draw_issues(f, app);
    }
    if let Some(form) = &app.spawn
        && !app.workspace_empty()
    {
        // On the welcome screen the list is built in.
        draw_spawn_dialog(f, app, form);
    }
    if let Mode::SplitPick { dir, selected } = app.mode {
        draw_split_menu(f, app, dir, selected);
    }
    if let Mode::Overview { selected } = app.mode {
        draw_overview(f, app, selected);
    }
    if let Mode::Board { selected } = app.mode {
        draw_board(f, app, selected);
    }
    if let Mode::Files { selected } = app.mode {
        draw_files(f, app, selected);
    }
    if let Mode::Away { selected } = app.mode {
        draw_away(f, app, selected);
    }
    if let Mode::Navigator { selected } = app.mode {
        draw_navigator(f, app, selected);
    }
    if let Mode::WorkspaceCards { selected } = app.mode {
        draw_workspace_cards(f, app, selected);
    }
    if let Mode::Menu { on, selected } = app.mode {
        draw_menu(f, app, on, selected);
    }
    if let Mode::ThemePick { selected } = app.mode {
        draw_theme_menu(f, app, selected);
    }
    if let Mode::Palette { selected } = app.mode {
        draw_palette(f, app, selected);
    }
    if let Mode::Confirm(pending) = app.mode {
        draw_confirm(f, app, pending);
    }
    if app.mode == Mode::PrPreview {
        draw_pr_preview(f, app);
    }
    if app.mode == Mode::CatchUp {
        draw_catch_up(f, app);
    }
    if let Mode::Help { scroll } = app.mode {
        draw_help(f, app, scroll);
    }
    if app.mode == Mode::PhoneView {
        draw_phone_view(f, app);
    }
    if let Mode::PhoneDevices { selected } = app.mode {
        draw_phone_devices(f, app, selected);
    }
    if let Some((what, title)) = rename_target(app)
        && !renames_in_place(app, f.area(), what)
    {
        let theme = app.theme();
        let keys = hints(&theme, &[("enter", "save"), ("esc", "cancel")]);
        draw_input_dialog(f, &theme, title, &app.input, keys);
    }
    draw_toasts(f, app, areas.main);
}

/// Where each toast goes, with its index in [`App::toasts`]: stacked from the
/// top-right of `main`, leaving out those there are no rows for.
pub fn toast_areas(app: &App, main: Rect) -> Vec<(usize, Rect)> {
    const HEIGHT: u16 = 3;
    let fits = usize::from(main.height / HEIGHT);
    let place = |(row, (i, t)): (u16, (usize, &Toast))| {
        let wanted = u16::try_from(width(&t.text).saturating_add(4)).unwrap_or(u16::MAX);
        let w = wanted.min(main.width / 2);
        (
            i,
            Rect::new(main.right() - w, main.y + row * HEIGHT, w, HEIGHT),
        )
    };
    (0u16..)
        .zip(app.toasts.iter().enumerate())
        .take(fits)
        .map(place)
        .collect()
}

fn draw_toasts(f: &mut Frame, app: &App, main: Rect) {
    let theme = app.theme();
    let now = Instant::now();
    for (i, area) in toast_areas(app, main) {
        let Some(t) = app.toasts.iter().nth(i) else {
            continue;
        };
        let state = |s| state_glyph(s, app.frame, &theme);
        let (glyph, color) = match t.kind {
            ToastKind::Info => ("›", theme.accent),
            ToastKind::Warn => ("!", theme.warn),
            ToastKind::Waiting => state(AgentState::Waiting),
            ToastKind::Done => state(AgentState::Exited { code: Some(0) }),
            ToastKind::Failed => state(AgentState::Exited { code: Some(1) }),
        };
        let border = app
            .animations
            .then(|| theme.tint(color, app.toasts.fade(i, now, FLASH_FOR)))
            .flatten()
            .unwrap_or(color);
        let block = overlay_block(&theme).border_style(Style::default().fg(border));
        let inner = block.inner(area);
        let room = usize::from(inner.width).saturating_sub(2);
        let line = Line::from(vec![
            Span::styled(glyph, Style::default().fg(color)),
            Span::raw(" "),
            Span::raw(truncate(&t.text, room)),
        ]);
        f.render_widget(Clear, area);
        f.render_widget(block, area);
        f.render_widget(Paragraph::new(line), inner);
    }
}

/// The name being typed, and what to call its dialog.
fn rename_target(app: &App) -> Option<(PromptFor, &'static str)> {
    match app.mode {
        Mode::Prompt(what @ PromptFor::Rename(_)) => Some((what, "rename workspace")),
        Mode::Prompt(what @ PromptFor::RenamePane(_)) => Some((what, "rename agent")),
        _ => None,
    }
}

/// Whether the bar or the sidebar shows the entry being renamed. When neither
/// can, a dialog asks for the name instead.
fn renames_in_place(app: &App, screen: Rect, what: PromptFor) -> bool {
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

/// `key action` pairs, as the status line and the dialogs list them.
pub fn hints(theme: &Theme, pairs: &[(&'static str, &'static str)]) -> Vec<Span<'static>> {
    let key_style = Style::default().fg(theme.accent).bold();
    let mut spans = Vec::new();
    for (i, &(key, action)) in pairs.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("  "));
        }
        spans.push(Span::styled(key, key_style));
        spans.push(Span::raw(format!(" {action}")));
    }
    spans
}

/// A centered box with one line of input above its keys.
fn draw_input_dialog(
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

/// Whether a centered overlay is up. Menus that sit beside what they act on
/// don't count, and the theme preview needs true colors.
fn fades_background(app: &App, screen: Rect) -> bool {
    if let Some((what, _)) = rename_target(app) {
        return !renames_in_place(app, screen, what);
    }
    match app.mode {
        // On the welcome screen the agent list is the screen itself.
        Mode::Spawn => !app.workspace_empty(),
        Mode::Confirm(_)
        | Mode::SplitPick { .. }
        | Mode::Overview { .. }
        | Mode::Board { .. }
        | Mode::Files { .. }
        | Mode::Away { .. }
        | Mode::Navigator { .. }
        | Mode::WorkspaceCards { .. }
        | Mode::PrPreview
        | Mode::CatchUp
        | Mode::PhoneView
        | Mode::PhoneDevices { .. }
        | Mode::Help { .. }
        | Mode::Palette { .. }
        | Mode::Issues => true,
        _ => false,
    }
}

/// Mutes the text in `area`. `DIM` is rendered inconsistently and the default
/// theme's `Reset` colors can't be blended, so the foreground is replaced.
fn fade(buf: &mut Buffer, area: Rect, theme: &Theme) {
    let area = area.intersection(buf.area);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            cell.fg = theme.muted;
            cell.modifier.remove(Modifier::BOLD);
        }
    }
}

/// Where the menu for `on` goes: below a workspace's bar entry or the pointer,
/// moved as needed to fit the screen. `None` when the bar entry isn't on screen.
fn menu_area(app: &App, screen: Rect, on: MenuFor) -> Option<Rect> {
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
fn overlay_block(theme: &Theme) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .style(Style::default().fg(theme.text).bg(theme.base))
        .border_style(Style::default().fg(theme.accent))
}

/// The selected row of a menu.
fn menu_highlight(theme: &Theme) -> Style {
    Style::default().bg(theme.accent).fg(theme.on_accent).bold()
}

fn draw_menu(f: &mut Frame, app: &App, on: MenuFor, selected: usize) {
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

/// The text of a workspace's bar entry: `N:name`, plus `●k` when `k` of its
/// panes wait on the user.
/// While it is being renamed the entry is the input, cut to fit `room`.
fn bar_label(
    app: &App,
    n: usize,
    ws: &octo_protocol::WorkspaceInfo,
    room: usize,
) -> (String, usize) {
    if app.mode == Mode::Prompt(PromptFor::Rename(ws.id)) {
        let head = format!(" {n}:");
        let input = truncate_start(&app.input, room.saturating_sub(width(&head) + 2));
        return (format!("{head}{input}▏ "), 0);
    }
    let waiting = app.waiting_in(ws.id);
    let mut label = format!(" {n}:{}", ws.name);
    if waiting > 0 {
        label.push_str(&format!(" ●{waiting}"));
    }
    label.push(' ');
    (label, waiting)
}

/// The least a bar entry needs to be renamed in place.
const MIN_RENAME_ROOM: u16 = 12;

/// Where each workspace's entry sits in the bar. The one source for both
/// drawing and hit-testing; entries that don't fit are dropped.
fn bar_entries(app: &App, bar: Rect) -> Vec<(WorkspaceId, Rect)> {
    let mut x = bar.x;
    let right = bar.x.saturating_add(bar.width);
    let mut out = Vec::new();
    for (i, ws) in app.workspaces.iter().enumerate() {
        let room = right.saturating_sub(x);
        let renaming = app.mode == Mode::Prompt(PromptFor::Rename(ws.id));
        // Too narrow to type in: the dialog takes over.
        if renaming && room < MIN_RENAME_ROOM {
            break;
        }
        // Bounded by the bar's width.
        let w = width(&bar_label(app, i + 1, ws, room.into()).0) as u16;
        if x.saturating_add(w) > right {
            break;
        }
        out.push((ws.id, Rect::new(x, bar.y, w, 1)));
        x += w + 1;
    }
    out
}

fn draw_bar(f: &mut Frame, app: &App, bar: Rect) {
    let theme = &app.theme();
    let surface = Style::default().bg(theme.surface);
    f.render_widget(Block::default().style(surface.fg(theme.text)), bar);
    for (id, rect) in bar_entries(app, bar) {
        let Some((i, ws)) = app.workspaces.iter().enumerate().find(|(_, w)| w.id == id) else {
            continue;
        };
        let (label, waiting) = bar_label(app, i + 1, ws, rect.width.into());
        let style = if id == app.current {
            Style::default().bg(theme.accent).fg(theme.on_accent).bold()
        } else if waiting > 0 {
            surface.fg(theme.waiting)
        } else {
            surface.fg(theme.tab)
        };
        f.render_widget(Paragraph::new(Span::styled(label, style)), rect);
        draw_bar_drop_marker(f, app, id, rect);
    }
}

/// While a workspace is dragged, marks the trailing space of the entry it
/// would take the place of, pointing the way it would move.
fn draw_bar_drop_marker(f: &mut Frame, app: &App, id: WorkspaceId, rect: Rect) {
    let Some(drag) = app.workspace_drag else {
        return;
    };
    if drag.over != Some(id) || rect.is_empty() {
        return;
    }
    let at = |id| app.workspaces.iter().position(|w| w.id == id);
    let (Some(from), Some(to)) = (at(drag.workspace), at(id)) else {
        return;
    };
    let mark = if to < from { "◂" } else { "▸" };
    // The current entry is filled with the accent: there the mark keeps the
    // entry's own color, or it would not show.
    let cell = &mut f.buffer_mut()[(rect.right() - 1, rect.y)];
    cell.set_symbol(mark);
    if id != app.current {
        cell.set_fg(app.theme().accent);
    }
}

/// The pane's name, marked if it was brought back from an earlier server.
fn display_name(info: &PaneInfo) -> String {
    if info.restored {
        format!("↻ {}", info.name)
    } else {
        info.name.clone()
    }
}

/// The sidebar's frame. Drawing and hit-testing share it: the title takes a row.
fn sidebar_block() -> Block<'static> {
    Block::default().borders(Borders::RIGHT).title_top("")
}

/// The sidebar's right edge stands out while it is dragged.
fn edge_style(app: &App) -> Style {
    let theme = app.theme();
    let color = if app.sidebar_resize.is_some() {
        theme.accent
    } else {
        theme.border
    };
    Style::default().fg(color)
}

fn draw_sidebar(f: &mut Frame, app: &App, area: Rect) {
    let theme = &app.theme();
    let title = " octo ";
    let mut block = sidebar_block()
        .style(Style::default().fg(theme.text).bg(theme.base))
        .border_style(edge_style(app))
        .title(Line::from(title).bold());
    // The grouped sidebar counts each group in its heading instead.
    if app.sidebar_order == SidebarOrder::Created {
        let count = match app.panes.len() {
            1 => "1 agent ".to_owned(),
            n => format!("{n} agents "),
        };
        // One column of `area` is the border.
        if title.chars().count() + count.len() < usize::from(area.width) {
            block = block.title(Line::from(count).fg(theme.muted).right_aligned());
        }
    }
    let inner = block.inner(area);
    f.render_widget(block, area);

    let order = app.sidebar_order();
    let total = usize::from(inner.width);
    let focused = app.focused();
    let rows = sidebar_rows(app, inner);
    if let Some(area) = summary_area(&rows, inner) {
        draw_summary(f, app, &order, area);
    }
    // Every parent has its tree, or none does.
    let tree = rows
        .iter()
        .any(|(row, _)| matches!(row, SidebarRow::Subagents(_)));
    for (row, rect) in rows {
        let id = match row {
            SidebarRow::Heading(group, count) => {
                f.render_widget(sidebar_heading(theme, group, count, total), rect);
                continue;
            }
            SidebarRow::Pane(id) | SidebarRow::Subagents(id) => id,
        };
        let Some(i) = app.panes.iter().position(|p| p.info.id == id) else {
            continue;
        };
        let lines = match app.sidebar_order {
            _ if matches!(row, SidebarRow::Subagents(_)) => {
                sidebar_tree(app, &app.panes[i].info, total)
            }
            SidebarOrder::Created => {
                let n = order.iter().position(|&o| o == id).unwrap_or(0) + 1;
                sidebar_entry(app, i, n, total, rect.height, tree)
            }
            SidebarOrder::Attention => grouped_entry(app, &app.panes[i], total, rect.height, tree),
        };
        let mut style = Style::default();
        if focused == Some(id) {
            style = style.bg(theme.selection).add_modifier(Modifier::BOLD);
        }
        if matches!(row, SidebarRow::Pane(_)) {
            // Only the background: a blink stays on the glyph.
            style.bg = pulse_style(app, &app.panes[i]).bg.or(style.bg);
        }
        f.render_widget(Paragraph::new(lines).style(style), rect);
        if matches!(row, SidebarRow::Pane(_)) {
            draw_drop_marker(f, app, id, rect);
        }
    }
}

/// While an agent is dragged, marks the last column of the first line of the
/// entry it would take the place of, pointing the way it would move.
fn draw_drop_marker(f: &mut Frame, app: &App, pane: PaneId, rect: Rect) {
    let Some(drag) = app.sidebar_drag else {
        return;
    };
    if drag.over != Some(pane) || app.sidebar_order != SidebarOrder::Created || rect.is_empty() {
        return;
    }
    let order = app.sidebar_order();
    let at = |id| order.iter().position(|&o| o == id);
    let (Some(from), Some(to)) = (at(drag.pane), at(pane)) else {
        return;
    };
    let mark = if to < from { "▲" } else { "▼" };
    f.buffer_mut()[(rect.right() - 1, rect.y)]
        .set_symbol(mark)
        .set_fg(app.theme().accent);
}

/// The summary under the list: how many agents are in each state.
fn draw_summary(f: &mut Frame, app: &App, order: &[PaneId], area: Rect) {
    let kinds: Vec<summary::Kind> = order
        .iter()
        .filter_map(|id| app.panes.iter().find(|p| p.info.id == *id))
        .map(|p| summary::kind(p.info.state, p.info.needs_attention()))
        .collect();
    if let Some(line) = summary::line(&kinds, usize::from(area.width), &app.theme()) {
        f.render_widget(Paragraph::new(line), area);
    }
}

fn draw_rail(f: &mut Frame, app: &App, area: Rect) {
    let theme = &app.theme();
    let block = sidebar_block()
        .style(Style::default().fg(theme.text).bg(theme.base))
        .border_style(edge_style(app));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let focused = app.focused();
    // Under the glyphs, past the column of the marks.
    let count = |n: usize| format!(" {}", n.min(99));
    for (row, rect) in rail_rows(app, inner) {
        let line = match row {
            RailRow::Total(n) => Line::from(count(n)).fg(theme.muted),
            RailRow::Heading(group, n) => {
                let (_, color) = group_label(theme, group);
                Line::from(count(n)).fg(color).bold()
            }
            RailRow::Summary(group, n) => {
                let state = match group {
                    SidebarGroup::NeedsYou => AgentState::Waiting,
                    SidebarGroup::Working => AgentState::Working,
                    // Pins are counted by state, so no summary is `Pinned`.
                    SidebarGroup::Pinned | SidebarGroup::Quiet => AgentState::Idle,
                };
                let (glyph, _) = state_glyph(state, app.frame, theme);
                let (_, color) = group_label(theme, group);
                Line::from(format!(" {glyph}{}", n.min(99))).fg(color)
            }
            RailRow::Pane(id) => {
                let Some(p) = app.panes.iter().find(|p| p.info.id == id) else {
                    continue;
                };
                let (mark, _) = sidebar_marks(app, id);
                let (glyph, color) = sidebar_glyph(app, &p.info);
                let style = Style::default().fg(color).patch(pulse_style(app, p));
                Line::from(vec![mark, Span::styled(glyph, style)])
            }
        };
        let mut para = Paragraph::new(line);
        if focused.is_some_and(|id| row == RailRow::Pane(id)) {
            para = para.style(
                Style::default()
                    .bg(theme.selection)
                    .add_modifier(Modifier::BOLD),
            );
        }
        f.render_widget(para, rect);
        if let RailRow::Pane(id) = row {
            draw_drop_marker(f, app, id, rect);
        }
    }
}

/// A group's heading text and color.
fn group_label(theme: &Theme, group: SidebarGroup) -> (&'static str, Color) {
    match group {
        SidebarGroup::Pinned => (" PINNED", theme.accent),
        SidebarGroup::NeedsYou => (" NEEDS YOU", theme.waiting),
        SidebarGroup::Working => (" WORKING", theme.working),
        SidebarGroup::Quiet => (" QUIET", theme.muted),
    }
}

/// A group's name and how many agents are in it, with a rule between them if
/// there is room.
fn sidebar_heading(
    theme: &Theme,
    group: SidebarGroup,
    count: usize,
    total: usize,
) -> Line<'static> {
    let (name, color) = group_label(theme, group);
    let count = format!("{count} ");
    let pad = total.saturating_sub(name.len() + count.len());
    // A space on each side, and at least one column of rule.
    let gap = if pad < 3 {
        " ".repeat(pad)
    } else {
        format!(" {} ", "─".repeat(pad - 2))
    };
    Line::from(vec![
        Span::raw(name).fg(color).bold(),
        Span::raw(gap).fg(theme.border),
        Span::raw(count).fg(color).bold(),
    ])
}

/// The height of every sidebar entry and the blank rows between them, for `n`
/// entries in `height` rows.
fn sidebar_density(n: usize, height: u16) -> (u16, u16) {
    let height = usize::from(height);
    if (3 * n).saturating_sub(1) <= height {
        (2, 1)
    } else if 2 * n <= height {
        (2, 0)
    } else {
        (1, 0)
    }
}

/// One thing the sidebar lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidebarRow {
    /// A group's heading, with how many agents are in it.
    Heading(SidebarGroup, usize),
    Pane(PaneId),
    /// The tree of a pane's sub-agents, under its entry.
    Subagents(PaneId),
}

/// The most sub-agents a tree names.
const TREE_ROWS: usize = 3;

/// Where each visible sidebar row is drawn inside `inner`. The one source for
/// both drawing and hit-testing.
fn sidebar_rows(app: &App, inner: Rect) -> Vec<(SidebarRow, Rect)> {
    let rows = match app.sidebar_order {
        SidebarOrder::Created => {
            let order = app.sidebar_order();
            let (height, gap) = sidebar_density(order.len(), inner.height);
            list_rows(app, &order, inner, height, gap)
        }
        SidebarOrder::Attention => grouped_rows(app, inner),
    };
    with_trees(app, rows, inner)
}

/// The rows a pane's sub-agent tree takes.
fn tree_height(app: &App, pane: PaneId) -> u16 {
    let n = app
        .panes
        .iter()
        .find(|p| p.info.id == pane)
        .map_or(0, |p| p.info.subagents.len());
    // Bounded by `TREE_ROWS` and the row that counts the rest.
    (n.min(TREE_ROWS) + usize::from(n > TREE_ROWS)) as u16
}

/// Adds the sub-agent trees under their parents, if the rows left empty hold
/// all of them. Entries never shrink to make room.
fn with_trees(app: &App, rows: Vec<(SidebarRow, Rect)>, inner: Rect) -> Vec<(SidebarRow, Rect)> {
    let height = |row| match row {
        SidebarRow::Pane(id) => tree_height(app, id),
        _ => 0,
    };
    let used = rows.last().map_or(inner.y, |(_, r)| r.bottom());
    let needed: usize = rows.iter().map(|&(row, _)| usize::from(height(row))).sum();
    if needed > usize::from(inner.bottom().saturating_sub(used)) {
        return rows;
    }
    let mut shift = 0;
    let mut out = Vec::new();
    for (row, mut rect) in rows {
        rect.y += shift;
        out.push((row, rect));
        let h = height(row);
        if let SidebarRow::Pane(id) = row
            && h > 0
        {
            let tree = Rect::new(rect.x, rect.bottom(), rect.width, h);
            out.push((SidebarRow::Subagents(id), tree));
            shift += h;
        }
    }
    out
}

/// Where the summary goes: the bottom row of `inner`, if the rows left below
/// `rows` hold it plus a blank row above. Trees were added to `rows` first, so
/// they win.
fn summary_area(rows: &[(SidebarRow, Rect)], inner: Rect) -> Option<Rect> {
    let used = rows.last().map_or(inner.y, |(_, r)| r.bottom());
    let free = inner.bottom().saturating_sub(used);
    if free < summary::HEIGHT + 1 {
        return None;
    }
    Some(Rect::new(
        inner.x,
        inner.bottom() - summary::HEIGHT,
        inner.width,
        summary::HEIGHT,
    ))
}

/// A parent's tree block: its focus bar, then the tree under its glyph.
fn sidebar_tree(app: &App, info: &PaneInfo, total: usize) -> Vec<Line<'static>> {
    let (_, bar) = sidebar_marks(app, info.id);
    // The flat list has the agent's number before the glyph.
    let indent = match app.sidebar_order {
        SidebarOrder::Created => 2,
        SidebarOrder::Attention => 0,
    };
    // Bounded by the sidebar's width.
    let width = total.saturating_sub(1 + indent) as u16;
    subagents::tree_lines(&info.subagents, TREE_ROWS, width, app.frame, &app.theme())
        .into_iter()
        .map(|mut line| {
            let lead = [bar.clone(), Span::raw(" ".repeat(indent))];
            line.spans.splice(0..0, lead);
            line
        })
        .collect()
}

/// Entries of one height, one after another. Scrolls just enough to keep the
/// focused entry visible.
fn list_rows(
    app: &App,
    order: &[PaneId],
    inner: Rect,
    height: u16,
    gap: u16,
) -> Vec<(SidebarRow, Rect)> {
    // Only one-line entries can overflow the list, so rows are entries here.
    let start = app
        .focused()
        .and_then(|f| order.iter().position(|&id| id == f))
        .map_or(0, |sel| (sel + 1).saturating_sub(inner.height.into()));
    let mut rows = Vec::new();
    let mut y = inner.y;
    let bottom = inner.y.saturating_add(inner.height);
    for &id in order.iter().skip(start) {
        let h = height.min(bottom.saturating_sub(y));
        if h == 0 {
            break;
        }
        rows.push((SidebarRow::Pane(id), Rect::new(inner.x, y, inner.width, h)));
        y = y.saturating_add(h + gap);
    }
    rows
}

/// The height of an entry of a pane whose state puts it in `group`. It never depends
/// on what the agent says, so rows hold still. With `expand`, the focused agent
/// keeps its lines when it goes quiet, as it does while the user types to it.
fn grouped_height(app: &App, group: SidebarGroup, pane: PaneId, expand: bool) -> u16 {
    let worktree = || {
        app.panes
            .iter()
            .any(|p| p.info.id == pane && p.info.branch.is_some())
    };
    match group {
        SidebarGroup::Quiet if !expand || app.focused() != Some(pane) => 1,
        SidebarGroup::NeedsYou | SidebarGroup::Quiet if worktree() => 3,
        SidebarGroup::Pinned
        | SidebarGroup::NeedsYou
        | SidebarGroup::Working
        | SidebarGroup::Quiet => 2,
    }
}

/// The grouped sidebar, in the roomiest layout that fits: full entries with a
/// blank row between groups, then without; the same two with a focused quiet
/// agent on one line, so focusing it never shrinks the others; then one line
/// each; with no room for the headings either, a plain list.
fn grouped_rows(app: &App, inner: Rect) -> Vec<(SidebarRow, Rect)> {
    let groups = app.sidebar_groups();
    // The blank rows between groups, whether a focused quiet agent is expanded,
    // and whether entries take one line.
    for (gap, expand, compact) in [
        (1, true, false),
        (0, true, false),
        (1, false, false),
        (0, false, false),
        (0, false, true),
    ] {
        let mut rows = Vec::new();
        let mut y = 0;
        for (i, (group, ids)) in groups.iter().enumerate() {
            if i > 0 {
                y += gap;
            }
            rows.push((SidebarRow::Heading(*group, ids.len()), y, 1));
            y += 1;
            for &id in ids {
                let height = if compact {
                    1
                } else {
                    // A pinned pane is as tall as its state's group.
                    let state = app.panes.iter().find(|p| p.info.id == id);
                    grouped_height(app, state.map_or(*group, |p| p.group), id, expand)
                };
                rows.push((SidebarRow::Pane(id), y, height));
                y += height;
            }
        }
        if y <= inner.height {
            return rows
                .into_iter()
                .map(|(row, y, height)| {
                    let rect = Rect::new(inner.x, inner.y + y, inner.width, height);
                    (row, rect)
                })
                .collect();
        }
    }
    let order: Vec<PaneId> = groups.into_iter().flat_map(|(_, ids)| ids).collect();
    list_rows(app, &order, inner, 1, 0)
}

/// One line of the rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RailRow {
    /// How many agents there are, over the flat list.
    Total(usize),
    /// How many agents are in the group listed below.
    Heading(SidebarGroup, usize),
    /// A group's count standing in for its agents, when they don't fit.
    Summary(SidebarGroup, usize),
    Pane(PaneId),
}

/// Where each rail row is drawn inside `inner`, in the sidebar's order: every
/// agent if they all fit, otherwise one count per group. The one source for
/// both drawing and hit-testing.
fn rail_rows(app: &App, inner: Rect) -> Vec<(RailRow, Rect)> {
    let fits = |rows: &[Option<RailRow>]| rows.len() <= usize::from(inner.height);
    // `None` is a blank row.
    let full = match app.sidebar_order {
        SidebarOrder::Created => {
            let order = app.sidebar_order();
            let mut rows = Vec::new();
            if !order.is_empty() {
                rows.push(Some(RailRow::Total(order.len())));
                rows.extend(order.into_iter().map(|id| Some(RailRow::Pane(id))));
            }
            Some(rows).filter(|r| fits(r))
        }
        // With a blank row between groups if there is room for it.
        SidebarOrder::Attention => [true, false].into_iter().find_map(|blank| {
            let mut rows = Vec::new();
            for (group, ids) in app.sidebar_groups() {
                if blank && !rows.is_empty() {
                    rows.push(None);
                }
                rows.push(Some(RailRow::Heading(group, ids.len())));
                rows.extend(ids.into_iter().map(|id| Some(RailRow::Pane(id))));
            }
            Some(rows).filter(|r| fits(r))
        }),
    };
    let rows = full.unwrap_or_else(|| {
        use SidebarGroup::{NeedsYou, Quiet, Working};
        [NeedsYou, Working, Quiet]
            .into_iter()
            .filter_map(|group| {
                let count = app.current_panes().filter(|p| p.group == group).count();
                (count > 0).then_some(Some(RailRow::Summary(group, count)))
            })
            .collect()
    });
    (inner.y..inner.bottom())
        .zip(rows)
        .filter_map(|(y, row)| Some((row?, Rect::new(inner.x, y, inner.width, 1))))
        .collect()
}

/// What leads an entry's lines: a full bar marks the focused agent; a thin one
/// on the first line, agents that are on screen in a split but not focused.
fn sidebar_marks(app: &App, pane: PaneId) -> (Span<'static>, Span<'static>) {
    let accent = Style::default().fg(app.theme().accent);
    if app.focused() == Some(pane) {
        let bar = Span::styled("▌", accent);
        return (bar.clone(), bar);
    }
    let mark = if app.splits.as_ref().is_some_and(|t| t.contains(pane)) {
        Span::styled("▎", accent)
    } else {
        Span::raw(" ")
    };
    (mark, Span::raw(" "))
}

/// The new name of an agent being renamed, with its cursor, in `room` columns.
fn rename_field(app: &App, room: usize) -> Span<'static> {
    let theme = app.theme();
    Span::styled(
        format!("{}▏", truncate_start(&app.input, room)),
        Style::default().bg(theme.accent).fg(theme.on_accent),
    )
}

/// The files the pane has changed that other agents have changed too.
fn shared_files(info: &PaneInfo) -> HashSet<&str> {
    info.overlaps
        .iter()
        .flat_map(|o| &o.files)
        .map(String::as_str)
        .collect()
}

/// `✉ N`, or nothing when no prompt is queued.
/// The space is for fonts that draw the envelope wider than its one cell.
fn queue_badge(info: &PaneInfo) -> Option<String> {
    (!info.queued.is_empty()).then(|| format!("✉ {}", info.queued.len()))
}

/// The blocks in a tile header's ratio bar.
const BAR: usize = 5;

/// How many of the [`BAR`] blocks stand for added lines. A side with any lines
/// gets at least one block.
fn ratio_blocks(c: DiffStat) -> usize {
    let (added, removed) = (u64::from(c.insertions), u64::from(c.deletions));
    let total = added + removed;
    if added == 0 {
        0
    } else if removed == 0 {
        BAR
    } else {
        let rounded = (2 * BAR as u64 * added + total) / (2 * total);
        // At most `BAR`, so it fits.
        (rounded as usize).clamp(1, BAR - 1)
    }
}

/// ` +N −M ▰▰▰▰▰` if it fits in `room` columns, else the counts alone, else
/// nothing. Nothing too when no lines have changed.
fn change_spans(c: Option<DiffStat>, room: usize, theme: &Theme) -> Vec<Span<'static>> {
    let Some(c) = c.filter(|c| c.insertions > 0 || c.deletions > 0) else {
        return Vec::new();
    };
    let mut spans = vec![
        Span::raw(format!(" +{}", c.insertions)).fg(theme.ok),
        Span::raw(format!(" −{}", c.deletions)).fg(theme.error),
    ];
    let counts: usize = spans.iter().map(Span::width).sum();
    if counts > room {
        return Vec::new();
    }
    if counts + 1 + BAR <= room {
        let green = ratio_blocks(c);
        spans.push(Span::raw(" "));
        if green > 0 {
            spans.push(Span::raw("▰".repeat(green)).fg(theme.ok));
        }
        if green < BAR {
            spans.push(Span::raw("▰".repeat(BAR - green)).fg(theme.error));
        }
    }
    spans
}

/// The marks of an agent's work that fit in `room` columns, and the columns they
/// take: the change stats win, then the queued prompts, then the count of
/// sub-agents (unless their `tree` is shown), then how it stands against its base, then the files it shares
/// with other agents, then the pull request.
fn sidebar_badges(
    app: &App,
    info: &PaneInfo,
    room: usize,
    tree: bool,
) -> (Vec<Span<'static>>, usize) {
    let theme = app.theme();
    let mut left = room;
    let (added, removed) = info
        .changes
        .filter(|c| c.insertions > 0 || c.deletions > 0)
        .map(|c| (format!(" +{}", c.insertions), format!(" −{}", c.deletions)))
        .filter(|(a, r)| a.chars().count() + r.chars().count() <= left)
        .unwrap_or_default();
    left -= added.chars().count() + removed.chars().count();
    let queued = queue_badge(info)
        .map(|b| format!(" {b}"))
        .filter(|s| width(s) <= left)
        .unwrap_or_default();
    left -= width(&queued);
    let subs = subagents::badge(info.subagents.len())
        .filter(|_| !tree)
        .map(|b| format!(" {b}"))
        .filter(|s| width(s) <= left)
        .unwrap_or_default();
    left -= width(&subs);
    let (base, base_color) = match &info.base {
        Some(b) if !b.conflicts.is_empty() => (" conflict".to_owned(), theme.error),
        Some(b) if b.behind > 0 => (format!(" ↓{}", b.behind), theme.muted),
        _ => (String::new(), theme.muted),
    };
    let base = if base.chars().count() <= left {
        base
    } else {
        String::new()
    };
    left -= base.chars().count();
    let shared = Some(shared_files(info).len())
        .filter(|&n| n > 0)
        .map(|n| format!(" ⚠{n}"))
        .filter(|s| width(s) <= left)
        .unwrap_or_default();
    left -= width(&shared);
    let pr = pr_or_issue_label(info)
        .map(|pr| format!(" {pr}"))
        .filter(|pr| width(pr) <= left)
        .unwrap_or_default();
    left -= width(&pr);
    let spans = vec![
        Span::raw(queued).fg(theme.accent),
        Span::raw(subs).fg(theme.working),
        Span::raw(base).fg(base_color),
        Span::raw(shared).fg(theme.warn),
        Span::raw(pr).fg(pr_color(info, &theme)),
        Span::raw(added).fg(theme.ok),
        Span::raw(removed).fg(theme.error),
    ];
    (spans, room - left)
}

fn sidebar_entry(
    app: &App,
    i: usize,
    n: usize,
    total: usize,
    height: u16,
    tree: bool,
) -> Vec<Line<'static>> {
    let p = &app.panes[i];
    let muted = app.theme().muted;
    let (glyph, color) = sidebar_glyph(app, &p.info);
    let glyph_style = Style::default().fg(color).patch(glyph_pulse(app, p));
    let (mark, bar) = sidebar_marks(app, p.info.id);
    let second = || sidebar_line2(app, &p.info, bar.clone(), 4, total);
    // The pin takes the place of the space after the number.
    let number = || {
        let gap = if p.info.pinned {
            Span::raw("⚑").fg(app.theme().accent)
        } else {
            Span::raw(" ")
        };
        [Span::raw(n.to_string()).fg(muted), gap]
    };
    let icon = profile_icon(app, &p.info);
    let icon_width = icon.as_ref().map_or(0, Span::width);
    if app.mode == Mode::Prompt(PromptFor::RenamePane(p.info.id)) {
        let number = number();
        // The mark, the number, the glyph and the cursor.
        let used: usize = number.iter().map(Span::width).sum();
        let room = total.saturating_sub(used + 4 + icon_width);
        let mut spans = vec![mark];
        spans.extend(number);
        spans.push(Span::styled(format!("{glyph} "), glyph_style));
        spans.extend(icon);
        spans.push(rename_field(app, room));
        let mut lines = vec![Line::from(spans)];
        if height > 1 {
            lines.push(second());
        }
        return lines;
    }
    let name_width = total.saturating_sub(5 + icon_width);
    let name = truncate(&display_name(&p.info), name_width);
    let pad = name_width.saturating_sub(width(&name));
    let (badges, _) = sidebar_badges(app, &p.info, pad, tree);
    let mut spans = vec![mark];
    spans.extend(number());
    spans.push(Span::styled(format!("{glyph} "), glyph_style));
    spans.extend(icon);
    spans.push(Span::raw(name));
    spans.extend(badges);
    let mut lines = vec![Line::from(spans)];
    if height > 1 {
        lines.push(second());
    }
    lines
}

/// An entry of the grouped sidebar. Its heading says the state, so there is no
/// state word; nor a number. `height` picks the lines: the name, what
/// the agent is doing, then its work against the base. The context gauge is on
/// the second line; an entry without one ends with the percentage instead.
fn grouped_entry(
    app: &App,
    p: &PaneEntry,
    total: usize,
    height: u16,
    tree: bool,
) -> Vec<Line<'static>> {
    let theme = app.theme();
    let (glyph, color) = sidebar_glyph(app, &p.info);
    let (mark, bar) = sidebar_marks(app, p.info.id);
    let style = Style::default().fg(color).patch(glyph_pulse(app, p));
    let glyph = Span::styled(format!("{glyph} "), style);
    let icon = profile_icon(app, &p.info);
    let icon_width = icon.as_ref().map_or(0, Span::width);
    let first = if app.mode == Mode::Prompt(PromptFor::RenamePane(p.info.id)) {
        // The mark, the glyph and the cursor.
        let field = rename_field(app, total.saturating_sub(4 + icon_width));
        let mut spans = vec![mark, glyph];
        spans.extend(icon);
        spans.push(field);
        Line::from(spans)
    } else {
        // Its room is taken from the name and the badges, so it always shows.
        let context = p.info.usage.as_ref().filter(|_| height < 2);
        let context = context.and_then(|u| usage::percent(u, &theme));
        let context_width = context.as_ref().map_or(0, |c| c.width() + 1);
        // The mark, the glyph and the icon are before the name.
        let name_width = total.saturating_sub(3 + icon_width + context_width);
        let name = truncate(&display_name(&p.info), name_width);
        let pad = name_width.saturating_sub(width(&name));
        // With a line of their own, the badges stay off this one.
        let (badges, used) = if height < 3 {
            sidebar_badges(app, &p.info, pad, tree)
        } else {
            (Vec::new(), 0)
        };
        let mut name = Span::raw(name);
        if p.group == SidebarGroup::Quiet && app.focused() != Some(p.info.id) {
            name = name.fg(theme.muted);
        }
        let mut spans = vec![mark, glyph];
        spans.extend(icon);
        spans.push(name);
        spans.extend(badges);
        spans.push(Span::raw(" ".repeat(pad - used)));
        if let Some(context) = context {
            spans.push(Span::raw(" "));
            spans.push(context);
        }
        Line::from(spans)
    };
    let mut lines = vec![first];
    if height > 1 {
        // Under the name.
        lines.push(sidebar_line2(app, &p.info, bar.clone(), 2, total));
    }
    if height > 2 {
        // Each badge brings its own leading space.
        let (badges, _) = sidebar_badges(app, &p.info, total.saturating_sub(2), tree);
        let mut spans = vec![bar, Span::raw(" ")];
        spans.extend(badges);
        lines.push(Line::from(spans));
    }
    lines
}

/// What the agent is doing, else its title.
fn sidebar_status(info: &PaneInfo) -> &str {
    let activity = info.activity.as_ref().map(|a| a.text.as_str());
    activity.or(info.title.as_deref()).unwrap_or_default()
}

/// An entry's second line, `indent` columns after the bar: the progress of an
/// unfinished todo list, then [`sidebar_status`] in the room that is left.
fn sidebar_line2(
    app: &App,
    info: &PaneInfo,
    bar: Span<'static>,
    indent: usize,
    total: usize,
) -> Line<'static> {
    let theme = app.theme();
    let mut room = total.saturating_sub(1 + indent);
    let mut spans = vec![bar, Span::raw(" ".repeat(indent))];
    if let Some(todos) = &info.todos {
        let progress = todo::compact(todos, room, &theme);
        if !progress.is_empty() {
            let used: usize = progress.iter().map(Span::width).sum();
            room = room.saturating_sub(used + 1);
            spans.extend(progress);
            spans.push(Span::raw(" "));
        }
    }
    let usage = info
        .usage
        .as_ref()
        .map_or_else(Vec::new, |u| usage::gauge(u, room, &theme));
    let used: usize = usage.iter().map(Span::width).sum();
    let gap = usize::from(used > 0);
    let status = truncate(sidebar_status(info), room.saturating_sub(used + gap));
    let pad = room.saturating_sub(width(&status) + used);
    spans.push(Span::raw(status).fg(theme.muted));
    if used > 0 {
        spans.push(Span::raw(" ".repeat(pad)));
        spans.extend(usage);
    }
    Line::from(spans)
}

/// What an empty workspace shows: the logo, where you are and what isn't
/// ready, then either the agent list or how to open it. When rows run out the
/// blank ones go first, then the logo, tagline, info row and problem row.
fn draw_welcome(f: &mut Frame, app: &App, main: Rect) {
    let theme = app.theme();
    let style = Style::default().fg(theme.text).bg(theme.base);
    f.render_widget(Block::default().style(style), main);

    let muted = |s: String| Line::from(s).fg(theme.muted);
    let no_profiles = || Line::from("The server offers no agent profiles.");
    // The body is a heading over the new agent form (if open) or a footer.
    let column = main.width.min(WELCOME_COLUMNS);
    let (head, form, footer) = match &app.spawn {
        Some(form) if !app.profiles.is_empty() => (
            if form.issues.is_empty() {
                Line::from("start an agent").bold()
            } else {
                let room = usize::from(column);
                Line::from(truncate(&issues_title(&form.issues), room)).bold()
            },
            spawn_form_lines(app, form, column.into(), main.height.into()),
            Vec::new(),
        ),
        _ if app.profiles.is_empty() => (no_profiles(), Vec::new(), Vec::new()),
        _ => (
            Line::from("press enter to start an agent").bold(),
            Vec::new(),
            vec![muted(format!(
                "{p} c new agent  {p} d detach",
                p = app.prefix
            ))],
        ),
    };

    let rows = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    let form_rows = rows(form.len());
    let info = launch_line(app, main.width.into());
    let problem = launch_problem(app).map(|line| fit_line(line, main.width.into()));

    // The heading, form and footer come first; the rest takes what is left.
    let body = form_rows.saturating_add(1 + rows(footer.len()));
    let mut left = main.height.saturating_sub(body);
    let mut take = |wanted: bool, n: u16| {
        let fits = wanted && n <= left;
        if fits {
            left -= n;
        }
        fits
    };
    let show_problem = take(problem.is_some(), 1);
    let show_info = take(info.is_some(), 1) && (show_problem || problem.is_none());
    let tagline =
        take(true, 1) && (show_info || info.is_none()) && (show_problem || problem.is_none());
    let logo = tagline && logo::WIDTH <= main.width && take(true, logo::HEIGHT);
    // Blank lines set the logo, the header rows and the form or footer apart.
    let logo_gap = take(logo, 1);
    let head_gap = take(tagline || show_info || show_problem, 1);
    let gap = take(!form.is_empty() || !footer.is_empty(), 1);

    let logo_rows = if logo {
        logo::HEIGHT + u16::from(logo_gap)
    } else {
        0
    };
    let total = body
        .saturating_add(logo_rows)
        .saturating_add(u16::from(tagline))
        .saturating_add(u16::from(show_info))
        .saturating_add(u16::from(show_problem))
        .saturating_add(u16::from(head_gap))
        .saturating_add(u16::from(gap));

    let mut y = main.y + main.height.saturating_sub(total) / 2;
    let line = |f: &mut Frame, y: u16, line: Line| {
        let area = Rect::new(main.x, y, main.width, 1).intersection(main);
        f.render_widget(Paragraph::new(line).centered(), area);
    };
    if logo {
        // Centered as one block: the lines differ in length.
        let x = main.x + (main.width - logo::WIDTH) / 2;
        let area = Rect::new(x, y, logo::WIDTH, logo::HEIGHT).intersection(main);
        let art = logo::lines(app.frame, app.animations, &theme);
        f.render_widget(Paragraph::new(art), area);
        y += logo_rows;
    }
    if tagline {
        line(f, y, muted(TAGLINE.into()));
        y += 1;
    }
    for (text, shown) in [(info, show_info), (problem, show_problem)] {
        if let Some(text) = text.filter(|_| shown) {
            line(f, y, text);
            y += 1;
        }
    }
    y += u16::from(head_gap);

    // On a tiny screen the form keeps its rows before the heading.
    if main.height > form_rows {
        line(f, y, head);
        y += 1;
    }
    y += u16::from(gap);
    if !form.is_empty() {
        let x = main.x + (main.width - column) / 2;
        let area = Rect::new(x, y, column, form_rows).intersection(main);
        f.render_widget(Paragraph::new(form), area);
    }
    for text in footer {
        line(f, y, text);
        y = y.saturating_add(1);
    }
}

/// `~/code/octo · ⎇ master · 3 changed · 4 issues (Ctrl-B I)`: the folder a
/// new agent starts in, and what the daemon has said about it so far.
fn launch_line(app: &App, width: usize) -> Option<Line<'static>> {
    let cwd = match &app.launch {
        Some(launch) => launch.cwd.clone(),
        None => app.default_folder()?,
    };
    let repo = app.launch.as_ref().and_then(|l| l.repo.as_ref());
    let branch = repo
        .and_then(|r| r.branch.as_deref())
        .map(|b| format!(" · ⎇ {b}"))
        .unwrap_or_default();
    let changed = match repo.map_or(0, |r| r.changed) {
        0 => String::new(),
        n => format!(" · {n} changed"),
    };
    let issues = match app.launch.as_ref().and_then(|l| l.github.as_ref()) {
        Some(&GithubStatus::OpenIssues(n)) if n > 0 => {
            // The daemon stops counting at 100.
            let count = if n >= 100 {
                "100+".to_owned()
            } else {
                n.to_string()
            };
            let s = if n == 1 { "" } else { "s" };
            format!(" · {count} issue{s} ({} I)", app.prefix)
        }
        _ => String::new(),
    };

    let folder = tilde(app.home.as_deref(), &cwd);
    let mut tail = format!("{branch}{changed}{issues}");
    for shorter in [format!("{branch}{changed}"), branch.clone()] {
        if self::width(&folder) + self::width(&tail) > width {
            tail = shorter;
        }
    }
    let room = width.saturating_sub(self::width(&tail));
    let text = if room >= 2 {
        format!("{}{tail}", truncate_start(&folder, room))
    } else {
        truncate(&format!("{folder}{tail}"), width)
    };
    Some(Line::from(text).fg(app.theme().muted))
}

/// The first thing that would keep an agent, or what the welcome screen
/// offers, from working.
fn launch_problem(app: &App) -> Option<Line<'static>> {
    let launch = app.launch.as_ref()?;
    let repo = launch.repo.as_ref();
    // Only the agent about to be started is worth a warning.
    let missing = app
        .spawn
        .as_ref()
        .and_then(|form| app.profiles.get(form.profile))
        .filter(|p| repo.is_some_and(|r| r.missing_profiles.contains(p)));
    let text = if repo.is_some_and(|r| r.git_missing) {
        "git is not installed".to_owned()
    } else if let Some(profile) = missing {
        format!("the command for {profile} is not installed")
    } else {
        match launch.github {
            Some(GithubStatus::NotInstalled) => "gh is not installed".to_owned(),
            Some(GithubStatus::NotLoggedIn) => "gh is not logged in: run gh auth login".to_owned(),
            _ => return None,
        }
    };
    Some(Line::from(text).fg(app.theme().warn))
}

/// `line`, a single span, cut to `width` columns.
fn fit_line(mut line: Line<'static>, width: usize) -> Line<'static> {
    for span in &mut line.spans {
        span.content = truncate(&span.content, width).into();
    }
    line
}

/// `folder` with the home directory written `~`.
fn tilde(home: Option<&str>, folder: &str) -> String {
    match home.and_then(|home| folder.strip_prefix(home)) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => folder.to_owned(),
    }
}

/// The smallest tile that still shows the exit card.
const EXIT_CARD_MIN: (u16, u16) = (24, 5);

fn draw_pane(f: &mut Frame, app: &App, id: PaneId, header: Rect, term: Rect) {
    let Some(entry) = app.panes.iter().find(|p| p.info.id == id) else {
        return;
    };
    let focused = app.focused() == Some(id);

    let theme = &app.theme();
    let (glyph, color) = state_glyph(entry.info.state, app.frame, theme);
    let bar = if focused {
        Span::styled("▌", Style::default().fg(theme.accent))
    } else {
        Span::raw(" ")
    };
    let name = Span::raw(display_name(&entry.info));
    let name = if focused {
        name.bold()
    } else {
        name.fg(theme.tab)
    };
    let mut spans = vec![
        bar,
        Span::styled(
            format!("{glyph} "),
            Style::default().fg(color).patch(glyph_pulse(app, entry)),
        ),
    ];
    spans.extend(profile_icon(app, &entry.info));
    spans.extend([
        name,
        Span::raw(" · ").fg(theme.muted),
        Span::styled(entry.info.state.label(), Style::default().fg(color)),
    ]);
    if let AgentState::Exited { code } = entry.info.state {
        let code = code.map_or("signal".to_owned(), |c| c.to_string());
        spans.push(Span::raw(format!(" ({code})")).fg(theme.muted));
    }
    let used: usize = spans.iter().map(Span::width).sum();
    // The place is pinned right, one column from the edge, and keeps its tail.
    // The activity gets what is left.
    let mut end = usize::from(header.width);
    let place = entry
        .info
        .branch
        .as_ref()
        .or(entry.info.cwd.as_ref())
        .map(|p| truncate_start(p, usize::from(header.width / 3)))
        .filter(|p| !p.is_empty() && used + width(p) + 2 <= end)
        .map(|p| {
            let w = width(&p);
            end -= w + 2;
            // Bounded by the header's width.
            let w = w as u16;
            (
                p,
                Rect::new(header.right() - w - 1, header.y, w, header.height),
            )
        });
    // The changes get room first, then each badge that fits whole. The activity
    // comes last.
    let mut used = used;
    let changes = change_spans(entry.info.changes, end.saturating_sub(used + 3), theme);
    if !changes.is_empty() {
        used += 2 + changes.iter().map(Span::width).sum::<usize>();
        spans.push(Span::raw(" ·").fg(theme.muted));
        spans.extend(changes);
    }
    if let Some(count) = entry.info.todos.as_ref().map(todo::count)
        && used + 3 + width(&count) <= end
    {
        used += 3 + width(&count);
        spans.push(Span::raw(" · ").fg(theme.muted));
        spans.push(Span::raw(count).fg(theme.muted));
    }
    if let Some(badge) = subagents::badge(entry.info.subagents.len())
        && used + 3 + width(&badge) <= end
    {
        used += 3 + width(&badge);
        spans.push(Span::raw(" · ").fg(theme.muted));
        spans.push(Span::raw(badge).fg(theme.working));
    }
    if let Some(badge) = queue_badge(&entry.info)
        && used + 3 + width(&badge) <= end
    {
        used += 3 + width(&badge);
        spans.push(Span::raw(" · ").fg(theme.muted));
        spans.push(Span::raw(badge).fg(theme.accent));
    }
    if let Some(activity) = &entry.info.activity {
        let room = end.saturating_sub(used + 3);
        if room > 0 {
            let color = if activity.kind == octo_protocol::ActivityKind::Permission {
                theme.waiting
            } else {
                theme.muted
            };
            spans.push(Span::raw(" · ").fg(theme.muted));
            spans.push(Span::styled(
                truncate(&activity.text, room),
                Style::default().fg(color),
            ));
        }
    }
    let surface = if focused {
        theme.surface_focused
    } else {
        theme.surface
    };
    let header_bg = pulse_style(app, entry).bg.unwrap_or(surface);
    f.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().fg(theme.text).bg(header_bg)),
        header,
    );
    if let Some((place, rect)) = place {
        f.render_widget(
            Paragraph::new(place).style(Style::default().fg(theme.muted)),
            rect,
        );
    }

    if focused && let Some(diff) = &app.diff {
        let drafts = app.drafts.get(&diff.pane).map_or(&[][..], Vec::as_slice);
        let (panel, area) = diff_areas(app, diff, term);
        if let Some(panel) = panel {
            let shared = app
                .panes
                .iter()
                .find(|p| p.info.id == diff.pane)
                .map(|p| shared_files(&p.info))
                .unwrap_or_default();
            draw_file_panel(f, diff, drafts, &shared, theme, panel);
        }
        diff::draw(f, diff, drafts, theme, area);
        return;
    }

    // A pane being selected in shows its frozen copy.
    let selection = app.selection.as_ref().filter(|s| s.pane() == entry.info.id);
    let screen = selection.map_or_else(|| entry.mirror.screen(), |s| s.screen());
    let matches = app.search.as_ref().filter(|_| focused).and_then(|search| {
        Some(Matches {
            query: search.query.as_ref()?,
            current: search.current,
            style: Style::default().bg(theme.selection),
            current_style: Style::default().bg(theme.accent).fg(theme.on_accent),
        })
    });
    // An exited pane keeps its last screen, dimmed, under a card with how it
    // ended. The card gets out of the way when the output is being read.
    let card = exit_card_over(app, id, term.width, term.height);
    let term_view = TermView::new(screen)
        .selection(selection)
        .matches(matches)
        .dim(card);
    f.render_widget(term_view, term);
    if card {
        let prefix = app.prefix.to_string();
        let lines = exit_card_lines(
            &entry.info,
            octo_protocol::now_ms(),
            &prefix,
            term.width,
            theme,
        );
        let inner_w = lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 2;
        let w = (inner_w + 2).clamp(EXIT_CARD_MIN.0, term.width);
        let h = (lines.len() as u16 + 2).min(term.height);
        let area = Rect::new(
            term.x + (term.width - w) / 2,
            term.y + (term.height - h) / 2,
            w,
            h,
        );
        f.render_widget(Clear, area);
        let block = overlay_block(theme);
        let inner = block.inner(area);
        f.render_widget(block, area);
        f.render_widget(Paragraph::new(lines).centered(), inner);
    }
    if focused
        && selection.is_none()
        && app.mode == Mode::Normal
        && !screen.hide_cursor()
        && !entry.info.state.is_exited()
    {
        let (row, col) = screen.cursor_position();
        if row < term.height && col < term.width {
            f.set_cursor_position((term.x + col, term.y + row));
        }
    }
}

/// The narrowest tile that still has room for the diff's file panel.
const PANEL_FROM: u16 = 90;

/// Splits a diff's tile into the file panel, if it shows, and the patch. The
/// column between them is the divider.
pub fn diff_areas(app: &App, diff: &DiffView, term: Rect) -> (Option<Rect>, Rect) {
    if !app.diff_files || term.width < PANEL_FROM || diff.parsed.files.len() < 2 {
        return (None, term);
    }
    let width = (term.width / 4).clamp(20, 36);
    let panel = Rect { width, ..term };
    let patch = Rect {
        x: term.x + width + 1,
        width: term.width - width - 1,
        ..term
    };
    (Some(panel), patch)
}

/// A row of the diff's file panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileRow {
    /// The directory the files below it are in.
    Dir(String),
    /// An index into the files of the diff.
    File(usize),
}

/// The file the diff's cursor is in.
fn cursor_file(diff: &DiffView) -> Option<usize> {
    diff.parsed.rows.get(diff.cursor).and_then(|r| r.file)
}

/// The rows on screen in `panel`, scrolled so that the cursor's file is one
/// of them.
pub fn file_rows(diff: &DiffView, panel: Rect) -> Vec<(FileRow, Rect)> {
    let mut rows = Vec::new();
    let mut last = "";
    for (index, file) in diff.parsed.files.iter().enumerate() {
        let dir = file.path.rsplit_once('/').map_or("", |(dir, _)| dir);
        if dir != last && !dir.is_empty() {
            rows.push(FileRow::Dir(dir.to_owned()));
        }
        last = dir;
        rows.push(FileRow::File(index));
    }
    let height = usize::from(panel.height);
    let at = cursor_file(diff)
        .and_then(|file| rows.iter().position(|r| *r == FileRow::File(file)))
        .unwrap_or(0);
    let offset = (at + 1)
        .saturating_sub(height)
        .min(rows.len().saturating_sub(height));
    rows.into_iter()
        .skip(offset)
        .zip(panel.y..panel.bottom())
        .map(|(row, y)| (row, Rect::new(panel.x, y, panel.width, 1)))
        .collect()
}

/// The changed files, and the divider to their right.
fn draw_file_panel(
    f: &mut Frame,
    diff: &DiffView,
    drafts: &[Comment],
    shared: &HashSet<&str>,
    theme: &Theme,
    panel: Rect,
) {
    let base = Style::default().fg(theme.text).bg(theme.base);
    let muted = Style::default().fg(theme.muted);
    f.render_widget(Block::new().style(base), panel);
    for y in panel.y..panel.bottom() {
        let divider = Rect::new(panel.right(), y, 1, 1);
        f.render_widget(Paragraph::new("│").style(base.fg(theme.muted)), divider);
    }
    let room = usize::from(panel.width);
    for (row, rect) in file_rows(diff, panel) {
        let index = match row {
            FileRow::Dir(dir) => {
                let dir = format!("{}/", printable(&dir));
                let line = Line::styled(truncate_start(&dir, room), muted);
                f.render_widget(Paragraph::new(line).style(base), rect);
                continue;
            }
            FileRow::File(index) => index,
        };
        let Some(file) = diff.parsed.files.get(index) else {
            continue;
        };
        let viewed = diff.viewed.get(index) == Some(&true);
        let color = |c: Color| {
            if viewed {
                muted
            } else {
                Style::default().fg(c)
            }
        };
        let (dir, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
        let head = match (viewed, dir.is_empty()) {
            (true, true) => "✓ ",
            (true, false) => "✓  ",
            (false, true) => "  ",
            (false, false) => "   ",
        };

        let mut tail = Vec::new();
        if shared.contains(file.path.as_str()) {
            tail.push(Span::styled(" ⚠", color(theme.warn)));
        }
        let in_file =
            |c: &&Comment| diff.parsed.rows.get(c.rows.0).and_then(|r| r.file) == Some(index);
        let comments: Vec<&Comment> = drafts.iter().filter(in_file).collect();
        if !comments.is_empty() {
            let outdated = comments.iter().any(|c| c.outdated);
            let mark = if outdated { theme.warn } else { theme.accent };
            tail.push(Span::styled(format!(" ●{}", comments.len()), color(mark)));
        }
        tail.push(Span::styled(format!(" +{}", file.added), color(theme.ok)));
        tail.push(Span::styled(
            format!(" −{}", file.removed),
            color(theme.error),
        ));

        let taken: usize = width(head) + tail.iter().map(Span::width).sum::<usize>();
        let name = truncate_start(&printable(name), room.saturating_sub(taken));
        let gap = room.saturating_sub(taken + width(&name));
        let mut spans = vec![
            Span::styled(head, color(theme.text)),
            Span::styled(name, color(theme.text)),
            Span::raw(" ".repeat(gap)),
        ];
        spans.extend(tail);
        let style = if cursor_file(diff) == Some(index) {
            base.bg(theme.selection)
        } else {
            base
        };
        f.render_widget(Paragraph::new(Line::from(spans)).style(style), rect);
    }
}

/// File contents may hold tabs or escapes; never send them raw.
pub fn printable(s: &str) -> String {
    s.replace('\t', "    ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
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

fn draw_confirm(f: &mut Frame, app: &App, pending: Pending) {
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

/// The preview's box: centered, above the status line.
fn preview_area(screen: Rect) -> Rect {
    let width = (screen.width * 4 / 5).max(40).min(screen.width);
    let height = screen.height.saturating_sub(3).max(3).min(screen.height);
    Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + screen.height.saturating_sub(height + 1) / 2,
        width,
        height,
    )
}

/// Columns and rows of text the preview shows on this screen.
pub fn pr_preview_size(screen: Rect) -> (u16, u16) {
    let area = preview_area(screen);
    // A border and a space on each side; a border above and below.
    (area.width.saturating_sub(4), area.height.saturating_sub(2))
}

fn draw_pr_preview(f: &mut Frame, app: &App) {
    let Some(preview) = &app.pr_preview else {
        return;
    };
    let area = preview_area(f.area());
    let (cols, height) = pr_preview_size(f.area());
    let rows = review::wrap(&preview.text, cols.into());
    let first = preview.scroll.min(rows.len().saturating_sub(height.into()));
    let last = rows.len().min(first + usize::from(height));
    let title = format!(
        " send to agent: PR #{}  {}-{last}/{} ",
        preview.number,
        first + 1,
        rows.len()
    );
    let lines: Vec<Line> = rows[first..last]
        .iter()
        .map(|row| Line::from(row.as_str()))
        .collect();
    let block = overlay_block(&app.theme())
        .title(title)
        .padding(Padding::horizontal(1));
    f.render_widget(Clear, area);
    f.render_widget(Paragraph::new(lines).block(block), area);
}

fn draw_catch_up(f: &mut Frame, app: &App) {
    let Some(view) = &app.catch_up else {
        return;
    };
    let Some(entry) = app.panes.iter().find(|p| p.info.id == view.pane) else {
        return;
    };
    let area = preview_area(f.area());
    let (cols, height) = pr_preview_size(f.area());
    let rows = catch_up::rows(&view.data, &entry.info, cols.into());
    let first = view.scroll.min(rows.len().saturating_sub(height.into()));
    let last = rows.len().min(first + usize::from(height));
    let title = format!(
        " catch me up: {}  {}-{last}/{} ",
        display_name(&entry.info),
        first + 1,
        rows.len()
    );
    let lines: Vec<Line> = rows[first..last]
        .iter()
        .map(|row| {
            let line = Line::from(row.text.as_str());
            if row.title { line.bold() } else { line }
        })
        .collect();
    let block = overlay_block(&app.theme())
        .title(title)
        .padding(Padding::horizontal(1));
    f.render_widget(Clear, area);
    f.render_widget(Paragraph::new(lines).block(block), area);
}

/// The phone view's QR code, address and state. The code is left out when the
/// screen is too small for all of it.
fn draw_phone_view(f: &mut Frame, app: &App) {
    let theme = app.theme();
    let screen = f.area();
    let status = app.web.clone().unwrap_or_default();
    // A border and a space on each side.
    let room = usize::from(screen.width.saturating_sub(4)).max(1);
    let chunks = |text: &str| -> Vec<String> {
        let chars: Vec<char> = printable(text).chars().collect();
        chars.chunks(room).map(|c| c.iter().collect()).collect()
    };

    let build = |with_alt: bool| -> Vec<Line> {
        let mut text: Vec<Line> = Vec::new();
        match &status.url {
            Some(url) => text.extend(chunks(url).into_iter().map(Line::from)),
            None if !status.enabled => text.push("not being served".into()),
            None => {}
        }
        if let Some(alt) = status.alt_url.as_deref().filter(|_| with_alt) {
            let dim = Style::default().fg(theme.muted);
            text.push(Line::from("on the same Wi-Fi:").style(dim));
            text.extend(chunks(alt).into_iter().map(Line::from));
        }
        if let Some(error) = &status.error {
            let style = Style::default().fg(theme.warn);
            text.extend(
                chunks(error)
                    .into_iter()
                    .map(|l| Line::from(l).style(style)),
            );
        }
        if let Some(pair) = status.pair.as_ref().filter(|_| status.enabled) {
            let dim = Style::default().fg(theme.muted);
            let access = if pair.reply { "can reply" } else { "read-only" };
            let line = if now_ms() >= pair.expires_ms {
                "code expired, press n".to_string()
            } else {
                format!("single use · expires {} · {access}", clock(pair.expires_ms))
            };
            text.push(Line::from(line).style(dim));
        }
        if status.enabled && !status.reply {
            let dim = Style::default().fg(theme.muted);
            text.push(Line::from("replies are off in config").style(dim));
        }
        text.push(Line::from(hints(
            &theme,
            &[
                ("t", "toggle"),
                ("n", "new code"),
                ("r", "read/reply"),
                ("d", "devices"),
                ("esc", "close"),
            ],
        )));
        text
    };

    // The borders, above the status line.
    let above = usize::from(screen.height.saturating_sub(1));
    let qr = status
        .pair
        .as_ref()
        .filter(|p| status.enabled && now_ms() < p.expires_ms)
        .map(|p| p.url.as_str())
        .and_then(phone::qr_lines);
    let fit = |text: &[Line]| -> Vec<String> {
        qr.clone()
            .filter(|code| {
                let fits_width = code.first().is_some_and(|l| width(l) <= room);
                fits_width && code.len() + text.len() + 2 <= above
            })
            .unwrap_or_default()
    };
    // Drop the second address before the code.
    let mut text = build(true);
    let mut code = fit(&text);
    if code.is_empty() && status.alt_url.is_some() {
        let short = build(false);
        let short_code = fit(&short);
        if !short_code.is_empty() {
            text = short;
            code = short_code;
        }
    }
    // Black on white whatever the theme, as cameras expect.
    let ink = Style::default()
        .fg(Color::Indexed(16))
        .bg(Color::Indexed(231));
    let mut lines: Vec<Line> = code
        .into_iter()
        .map(|l| Line::from(Span::styled(l, ink)))
        .collect();
    lines.extend(text);

    let title = if status.enabled { "on" } else { "off" };
    let title = format!(" phone view: {title} ");
    let widest = lines.iter().map(Line::width).max().unwrap_or(0);
    let columns = widest.max(width(&title)) + 4;
    let columns = u16::try_from(columns).unwrap_or(u16::MAX).min(screen.width);
    let height = u16::try_from(lines.len() + 2)
        .unwrap_or(u16::MAX)
        .min(screen.height.saturating_sub(1));
    let area = Rect::new(
        screen.x + (screen.width - columns) / 2,
        screen.y + screen.height.saturating_sub(height + 1) / 2,
        columns,
        height,
    );
    let block = overlay_block(&theme)
        .title(title)
        .padding(Padding::horizontal(1));
    f.render_widget(Clear, area);
    f.render_widget(Paragraph::new(lines).block(block), area);
}

/// Milliseconds since the Unix epoch.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The time of day (UTC) of `ms` since the epoch, as `HH:MM:SS UTC`.
fn clock(ms: u64) -> String {
    let day = ms / 1000 % 86_400;
    format!("{:02}:{:02}:{:02} UTC", day / 3600, day / 60 % 60, day % 60)
}

/// How long ago `then` was, in the biggest unit that fits.
fn ago(now: u64, then: u64) -> String {
    let secs = now.saturating_sub(then) / 1000;
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86_400 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

/// The paired devices, one per row, with the one selected highlighted.
fn draw_phone_devices(f: &mut Frame, app: &App, selected: usize) {
    let theme = app.theme();
    let screen = f.area();
    let devices = app.web.as_ref().map_or(&[][..], |w| &w.devices[..]);
    let now = now_ms();
    let items: Vec<ListItem> = devices
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let access = if d.reply { "reply" } else { "read" };
            let text = format!(
                " {} {} {access} {} ",
                printable(&d.name),
                printable(&d.id),
                ago(now, d.last_seen_ms)
            );
            let item = ListItem::new(text);
            if i == selected {
                item.style(menu_highlight(&theme))
            } else {
                item
            }
        })
        .collect();
    let empty = items.is_empty();
    let keys = hints(
        &theme,
        &[
            ("j/k", "move"),
            ("x", "revoke"),
            ("X", "revoke all"),
            ("esc", "back"),
        ],
    );
    let rows = if empty { 2 } else { items.len() + 1 };
    let rows = u16::try_from(rows).unwrap_or(u16::MAX);
    let columns = screen.width.min(60);
    let height = (rows + 2).min(screen.height.saturating_sub(1));
    let area = Rect::new(
        screen.x + (screen.width - columns) / 2,
        screen.y + screen.height.saturating_sub(height + 1) / 2,
        columns,
        height,
    );
    let block = overlay_block(&theme).title(" paired devices ");
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    let (list, foot) = (
        Rect::new(
            inner.x,
            inner.y,
            inner.width,
            inner.height.saturating_sub(1),
        ),
        Rect::new(
            inner.x,
            inner.y + inner.height.saturating_sub(1),
            inner.width,
            1,
        ),
    );
    if empty {
        f.render_widget(Paragraph::new("no paired devices"), list);
    } else {
        let mut state = ListState::default().with_selected(Some(selected));
        f.render_stateful_widget(List::new(items), list, &mut state);
    }
    f.render_widget(Paragraph::new(Line::from(keys)), foot);
}

/// The keys of the open reply.
pub fn reply_keys(app: &App) -> Vec<Span<'static>> {
    let theme = app.theme();
    match app.reply.as_ref().map(|r| r.kind) {
        Some(ReplyKind::Text) => hints(&theme, &[("enter", "send"), ("esc", "cancel")]),
        Some(ReplyKind::Queue) => hints(&theme, &[("enter", "queue"), ("esc", "cancel")]),
        Some(ReplyKind::Keys) => hints(
            &theme,
            &[("1/2/3", "choose"), ("d", "deny"), ("esc", "cancel")],
        ),
        None => Vec::new(),
    }
}

/// The reply at the foot of its card: a rule, then the input or the keys.
fn draw_card_reply(f: &mut Frame, app: &App, kind: ReplyKind, area: Rect) {
    let theme = app.theme();
    let [rule, row] = Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);
    let columns = usize::from(area.width);
    let mut line = "─".repeat(columns);
    if kind == ReplyKind::Queue
        && let Some(info) = app
            .reply
            .as_ref()
            .and_then(|r| app.panes.iter().find(|p| p.info.id == r.pane))
    {
        let name = display_name(&info.info);
        let title = truncate(&format!(" queue for {name} "), columns.saturating_sub(1));
        line = format!("─{title}");
        line.push_str(&"─".repeat(columns.saturating_sub(width(&line))));
    }
    f.render_widget(
        Paragraph::new(line).style(Style::default().fg(theme.accent)),
        rule,
    );
    let line = match kind {
        ReplyKind::Text | ReplyKind::Queue => {
            // The prompt mark and the cursor.
            let text = truncate_start(&app.input, columns.saturating_sub(3));
            Line::from(vec![
                Span::styled("› ", Style::default().fg(theme.accent).bold()),
                Span::raw(format!("{text}▏")),
            ])
        }
        ReplyKind::Keys => Line::from(reply_keys(app)),
    };
    f.render_widget(
        Paragraph::new(line).style(Style::default().fg(theme.text)),
        row,
    );
}

/// One group as lines (title first), and the width they need.
fn key_column(group: &Group, theme: &Theme) -> (Vec<Line<'static>>, u16) {
    let rows: Vec<(String, &str)> = group
        .entries
        .iter()
        .filter_map(|entry| match *entry {
            Entry::One(command) => command.key().map(|key| (key.to_string(), command.label())),
            Entry::Palette(_) => None,
            Entry::Keys { keys, label, .. } => Some((keys.to_string(), label)),
        })
        .collect();
    let key_width = rows
        .iter()
        .map(|(k, _)| k.chars().count())
        .max()
        .unwrap_or(0);
    let mut lines = vec![Line::from(group.title).bold()];
    lines.extend(rows.into_iter().map(|(k, what)| {
        Line::from(vec![
            Span::styled(
                format!("{k:<key_width$}"),
                Style::default().fg(theme.accent).bold(),
            ),
            Span::raw(format!(" {what}")),
        ])
    }));
    let width = lines.iter().map(Line::width).max().unwrap_or(0);
    (lines, u16::try_from(width).unwrap_or(u16::MAX))
}

/// The menu of prefix commands, sitting on the status line. Columns that don't
/// fit side by side wrap onto a further row.
fn draw_prefix_menu(f: &mut Frame, app: &App, status: Rect) {
    const GAP: u16 = 3;
    let screen = f.area();
    // Borders and one column of padding on each side.
    let room = screen.width.saturating_sub(4);
    let review = app.focused_entry().is_some_and(|e| e.info.branch.is_some());

    let (mut x, mut y, mut row_height, mut width) = (0u16, 0u16, 0u16, 0u16);
    let mut columns = Vec::new();
    for group in GROUPS.iter().filter(|g| review || !g.review) {
        let (lines, w) = key_column(group, &app.theme());
        if x > 0 && x.saturating_add(w) > room {
            y = y.saturating_add(row_height + 1);
            (x, row_height) = (0, 0);
        }
        let h = lines.len() as u16;
        columns.push((Rect::new(x, y, w, h), lines));
        row_height = row_height.max(h);
        width = width.max(x.saturating_add(w));
        x = x.saturating_add(w + GAP);
    }

    let height = y.saturating_add(row_height + 2);
    let area = Rect::new(
        screen.x,
        status.y.saturating_sub(height),
        width.saturating_add(4),
        height,
    )
    .intersection(Rect::new(
        screen.x,
        screen.y,
        screen.width,
        status.y - screen.y,
    ));
    let block = overlay_block(&app.theme()).title(" commands ");
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    for (rect, lines) in columns {
        let rect = Rect::new(
            inner.x + 1 + rect.x,
            inner.y + rect.y,
            rect.width,
            rect.height,
        )
        .intersection(inner);
        f.render_widget(Paragraph::new(lines), rect);
    }
}

/// A preset's swatches: a `●` per color, each between spaces.
const SWATCHES_WIDTH: u16 = 11;

/// The theme picker: bottom right, above the status line, so the sidebar and
/// pane headers stay visible during the preview.
fn theme_area(screen: Rect) -> Rect {
    // Borders, a space on each side of the longest name, and the swatches.
    let width = theme_name_width() as u16 + SWATCHES_WIDTH + 4;
    let height = Theme::presets().len() as u16 + 2;
    let above_status = Rect {
        height: screen.height.saturating_sub(1),
        ..screen
    };
    Rect::new(
        screen.right().saturating_sub(width).max(screen.x),
        above_status.bottom().saturating_sub(height).max(screen.y),
        width,
        height,
    )
    .intersection(above_status)
}

fn theme_name_width() -> usize {
    Theme::presets()
        .map(|(name, _)| name.len())
        .max()
        .unwrap_or(0)
}

/// The first row shown when only `height` fit. Used for both drawing and
/// hit-testing.
fn theme_offset(selected: usize, height: u16) -> usize {
    (selected + 1).saturating_sub(usize::from(height))
}

fn draw_theme_menu(f: &mut Frame, app: &App, selected: usize) {
    let area = theme_area(f.area());
    let block = overlay_block(&app.theme()).title(" theme ");
    let inner = block.inner(area);
    let width = theme_name_width();
    // The highlight covers only the name: a whole-row one would repaint the
    // swatches.
    let items: Vec<ListItem> = Theme::presets()
        .enumerate()
        .map(|(i, (name, preset))| {
            let label = Span::raw(format!(" {name:<width$} "));
            let label = if i == selected {
                label.style(menu_highlight(&app.theme()))
            } else {
                label
            };
            let swatch = Style::default().bg(preset.base);
            let mut spans = vec![label, Span::styled(" ", swatch)];
            for color in [
                preset.accent,
                preset.working,
                preset.waiting,
                preset.ok,
                preset.error,
            ] {
                spans.push(Span::styled("●", swatch.fg(color)));
                spans.push(Span::styled(" ", swatch));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    let mut state = ListState::default()
        .with_offset(theme_offset(selected, inner.height))
        .with_selected(Some(selected));
    f.render_widget(Clear, area);
    f.render_stateful_widget(List::new(items).block(block), area, &mut state);
}

/// Columns of the new agent form's labels.
const SPAWN_LABEL: usize = 10;
/// Same, when the task is a note on issues.
const NOTE_LABEL: usize = 17;
/// Most rows of the task shown at once.
const TASK_ROWS: usize = 6;

/// The new agent form in at most `height` rows of `width` columns. When short,
/// the blank rows go first, then the fields without the focus.
fn spawn_form_lines(
    app: &App,
    form: &SpawnForm,
    width: usize,
    height: usize,
) -> Vec<Line<'static>> {
    let theme = app.theme();
    let issues = !form.issues.is_empty();
    let label_width = if issues { NOTE_LABEL } else { SPAWN_LABEL };
    let room = width.saturating_sub(label_width);
    let focused = |field: Field| form.field == field;
    let cursor = |field: Field| if focused(field) { "▏" } else { "" };
    let muted = Style::default().fg(theme.muted);

    // A column is kept free for the cursor.
    let task = review::wrap(&form.task, room.saturating_sub(1));
    let first = task.len().saturating_sub(TASK_ROWS);
    let mut task: Vec<Vec<Span>> = task
        .into_iter()
        .skip(first)
        .map(|row| vec![Span::raw(row)])
        .collect();
    if let Some(last) = task.last_mut() {
        last.push(Span::raw(cursor(Field::Task)));
    }

    // Scrolled sideways just far enough to show the chosen agent.
    let chips: Vec<String> = app.profiles.iter().map(|p| format!(" {p} ")).collect();
    let chosen = form.profile.min(chips.len().saturating_sub(1));
    let mut start = 0;
    while start < chosen
        && chips[start..=chosen]
            .iter()
            .map(|c| self::width(c))
            .sum::<usize>()
            > room
    {
        start += 1;
    }
    let agents: Vec<Span> = chips
        .into_iter()
        .enumerate()
        .skip(start)
        .map(|(i, chip)| {
            if i == chosen {
                Span::styled(chip, menu_highlight(&theme))
            } else {
                Span::raw(chip)
            }
        })
        .collect();

    let fit = |s: &str| truncate_start(s, room.saturating_sub(1));
    let name = match &form.name {
        Some(name) if !name.trim().is_empty() => {
            vec![Span::raw(fit(name)), Span::raw(cursor(Field::Name))]
        }
        _ => match suggest_name(&form.task) {
            // Typing adds to the suggestion, but replaces the profile name.
            Some(name) if form.name.is_none() => vec![
                Span::styled(fit(&name), muted),
                Span::raw(cursor(Field::Name)),
            ],
            suggested => {
                let fallback = suggested
                    .or_else(|| app.profiles.get(form.profile).cloned())
                    .unwrap_or_default();
                vec![
                    Span::raw(cursor(Field::Name)),
                    Span::styled(fit(&fallback), muted),
                ]
            }
        },
    };

    let home = app.home.as_deref();
    let folder = match &form.folder {
        Some(folder) if !folder.trim().is_empty() => {
            vec![
                Span::raw(fit(&tilde(home, folder))),
                Span::raw(cursor(Field::Folder)),
            ]
        }
        edited => {
            let default = form.default_folder.as_deref().unwrap_or_default();
            let default = Span::styled(fit(&tilde(home, default)), muted);
            // Typing adds to the default, but replaces a cleared one.
            let cursor = Span::raw(cursor(Field::Folder));
            match edited {
                None => vec![default, cursor],
                Some(_) => vec![cursor, default],
            }
        }
    };

    let worktree = match form.worktree {
        _ if issues => "[x] required",
        true => "[x] on",
        false => "[ ] off",
    };

    let mut fields = [
        (
            Field::Task,
            if issues { "note (optional)" } else { "task" },
            task,
        ),
        (Field::Agent, "agent", vec![agents]),
        (Field::Name, "name", vec![name]),
        (Field::Folder, "folder", vec![folder]),
        (Field::Worktree, "worktree", vec![vec![Span::raw(worktree)]]),
    ]
    .to_vec();
    // An agent started on an issue is named after it.
    fields.retain(|(f, _, _)| !issues || *f != Field::Name);
    let rows = |fields: &[(Field, &str, Vec<Vec<Span>>)]| {
        fields.iter().map(|(_, _, rows)| rows.len()).sum::<usize>()
    };
    let spaced = rows(&fields) + fields.len() - 1 <= height;
    for field in [
        Field::Worktree,
        Field::Name,
        Field::Folder,
        Field::Agent,
        Field::Task,
    ] {
        if rows(&fields) > height && !focused(field) {
            fields.retain(|(f, _, _)| *f != field);
        }
    }

    let mut lines = Vec::new();
    for (field, label, rows) in fields {
        if spaced && !lines.is_empty() {
            lines.push(Line::default());
        }
        let style = if focused(field) {
            Style::default().fg(theme.accent).bold()
        } else {
            Style::default()
        };
        for (i, row) in rows.into_iter().enumerate() {
            let label = if i == 0 { label } else { "" };
            let mut spans = vec![Span::styled(format!("{label:<label_width$}"), style)];
            spans.extend(row);
            lines.push(Line::from(spans));
        }
    }
    // Only a focused task can still be too tall: its end stays.
    lines.split_off(lines.len().saturating_sub(height))
}

/// `Start from #142, #150`
fn issues_title(issues: &[u64]) -> String {
    let numbers: Vec<String> = issues.iter().map(|n| format!("#{n}")).collect();
    format!("Start from {}", numbers.join(", "))
}

fn draw_spawn_dialog(f: &mut Frame, app: &App, form: &SpawnForm) {
    let mut screen = f.area();
    screen.height = screen.height.saturating_sub(1);
    let columns = 64.min(screen.width);
    let title = match form.split {
        _ if !form.issues.is_empty() => {
            let room = usize::from(columns).saturating_sub(4);
            format!(" {} ", truncate(&issues_title(&form.issues), room))
        }
        None => " new agent ".to_owned(),
        Some((_, Dir::Right)) => " new agent · split right ".to_owned(),
        Some((_, Dir::Down)) => " new agent · split down ".to_owned(),
    };
    let block = overlay_block(&app.theme())
        .title(title)
        .padding(Padding::horizontal(1));
    let width = block.inner(Rect::new(0, 0, columns, 3)).width;
    let lines = spawn_form_lines(
        app,
        form,
        width.into(),
        screen.height.saturating_sub(2).into(),
    );
    let height = u16::try_from(lines.len())
        .unwrap_or(u16::MAX)
        .saturating_add(2)
        .min(screen.height);
    let area = Rect::new(
        screen.x + (screen.width - columns) / 2,
        screen.y + (screen.height - height) / 2,
        columns,
        height,
    );
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_split_menu(f: &mut Frame, app: &App, dir: Dir, selected: usize) {
    let choices = app.split_choices();
    let height = u16::try_from(choices.len())
        .unwrap_or(u16::MAX)
        .saturating_add(2);
    let width = 36;
    let screen = f.area();
    let area = Rect::new(
        screen.x + screen.width.saturating_sub(width) / 2,
        screen.y + screen.height.saturating_sub(height) / 2,
        width,
        height,
    )
    .intersection(screen);
    let items: Vec<ListItem> = choices
        .iter()
        .enumerate()
        .map(|(i, choice)| {
            let label = match *choice {
                SplitChoice::Pane(id) => app
                    .panes
                    .iter()
                    .find(|p| p.info.id == id)
                    .map_or_else(String::new, |p| display_name(&p.info)),
                SplitChoice::New(profile) => {
                    format!(
                        "new {}",
                        app.profiles.get(profile).map_or("", String::as_str)
                    )
                }
            };
            ListItem::new(Line::from(vec![
                Span::raw(format!(" {} ", i + 1)).fg(app.theme().muted),
                Span::raw(label),
            ]))
        })
        .collect();
    let title = match dir {
        Dir::Right => " split right ",
        Dir::Down => " split down ",
    };
    let list = List::new(items)
        .block(overlay_block(&app.theme()).title(title))
        .highlight_style(menu_highlight(&app.theme()));
    let mut state = ListState::default().with_selected(Some(selected));
    f.render_widget(Clear, area);
    f.render_stateful_widget(list, area, &mut state);
}

/// The overview overlay for `n` rows, centered on `screen`.
fn overview_area(screen: Rect, n: usize) -> Rect {
    let width = (screen.width * 4 / 5).max(40).min(screen.width);
    let height = u16::try_from(n)
        .unwrap_or(u16::MAX)
        .saturating_add(2)
        .min(screen.height);
    Rect::new(
        screen.x + screen.width.saturating_sub(width) / 2,
        screen.y + screen.height.saturating_sub(height) / 2,
        width,
        height,
    )
    .intersection(screen)
}

/// The cards of the overview, above the status line; `None` when they don't
/// fit and the list is shown instead.
pub fn overview_grid(app: &App, screen: Rect) -> Option<Grid> {
    let status = layout(screen, app.sidebar_cols(), app.show_bar()).status;
    let area = Rect {
        height: status.y.saturating_sub(screen.y),
        ..screen
    };
    Grid::new(area, app.overview_order().len())
}

/// How many cards sit side by side in the overview; 0 for its list.
pub fn overview_cols(app: &App, screen: Rect) -> usize {
    overview_grid(app, screen).map_or(0, |grid| grid.cols())
}

/// Every pane, waiting ones first (oldest first), then the rest: a card each,
/// or a row each when the screen is too small for cards.
fn draw_overview(f: &mut Frame, app: &App, selected: usize) {
    let order = app.overview_order();
    if let Some(grid) = overview_grid(app, f.area()) {
        let status = layout(f.area(), app.sidebar_cols(), app.show_bar()).status;
        let above = Rect {
            height: status.y.saturating_sub(f.area().y),
            ..f.area()
        };
        f.render_widget(Clear, above);
        let selected = selected.min(order.len().saturating_sub(1));
        for (i, area) in grid.cards(selected) {
            let entry = order
                .get(i)
                .and_then(|id| app.panes.iter().find(|p| p.info.id == *id));
            if let Some(entry) = entry {
                draw_card(f, app, entry, i == selected, area);
            }
        }
        return;
    }
    draw_overview_list(f, app, &order, selected);
    // The list has no card to type in.
    if let Some(reply) = &app.reply
        && let Some(entry) = app.panes.iter().find(|p| p.info.id == reply.pane)
    {
        let what = match reply.kind {
            ReplyKind::Queue => "queue for",
            ReplyKind::Text | ReplyKind::Keys => "reply to",
        };
        let title = format!("{what} {}", entry.info.name);
        draw_input_dialog(f, &app.theme(), &title, &app.input, reply_keys(app));
    }
}

fn draw_overview_list(f: &mut Frame, app: &App, order: &[PaneId], selected: usize) {
    let area = overview_area(f.area(), order.len());
    let inner_width = usize::from(area.width.saturating_sub(2));
    let now = octo_protocol::now_ms();

    let items: Vec<ListItem> = order
        .iter()
        .filter_map(|id| app.panes.iter().find(|p| p.info.id == *id))
        .map(|p| {
            let (glyph, color) = state_glyph(p.info.state, app.frame, &app.theme());
            let label = p.info.state.label();
            let stats = p
                .info
                .changes
                .filter(|c| c.insertions > 0 || c.deletions > 0)
                .map(|c| format!("+{}/-{}", c.insertions, c.deletions))
                .unwrap_or_default();
            let icon = profile_icon(app, &p.info);
            let icon_width = icon.as_ref().map_or(0, Span::width);
            let name_width = 14usize.saturating_sub(icon_width);
            let lead = format!(" {:>2} {glyph} ", p.info.id.0);
            let head = format!(
                "{:<name_width$} {:<9} {:>4} {:>9}  ",
                truncate(&display_name(&p.info), name_width),
                label,
                age_label(p.info.state_since, now),
                stats,
            );
            let used = lead.chars().count() + icon_width + head.chars().count();
            let mut rest = inner_width.saturating_sub(used);
            let queued = queue_badge(&p.info).filter(|b| width(b) < rest);
            if let Some(queued) = &queued {
                rest -= width(queued) + 1;
            }
            let badge = subagents::badge(p.info.subagents.len()).filter(|b| width(b) < rest);
            let last = match &p.info.activity {
                Some(activity) => activity.text.clone(),
                None => p.mirror.last_line().unwrap_or_default(),
            };
            let mut spans = vec![Span::styled(lead, Style::default().fg(color))];
            spans.extend(icon);
            spans.push(Span::styled(head, Style::default().fg(color)));
            if let Some(queued) = queued {
                spans.push(Span::raw(queued).fg(app.theme().accent));
                spans.push(Span::raw(" "));
            }
            if let Some(badge) = badge {
                rest -= width(&badge) + 1;
                spans.push(Span::raw(badge).fg(app.theme().working));
                spans.push(Span::raw(" "));
            }
            spans.push(Span::raw(truncate(&last, rest)).fg(app.theme().muted));
            ListItem::new(Line::from(spans))
        })
        .collect();
    let list = List::new(items)
        .block(overlay_block(&app.theme()).title(" overview "))
        .highlight_style(Style::default().bg(app.theme().selection).bold());
    let mut state = ListState::default().with_selected(Some(selected));
    f.render_widget(Clear, area);
    f.render_stateful_widget(list, area, &mut state);
}

/// Largest workspace card, border included.
const WORKSPACE_CARD_MAX: (u16, u16) = (60, 16);

/// The cards of the workspace switcher; `None` when there are fewer than 2
/// workspaces or the cards don't fit.
fn workspace_grid(app: &App, screen: Rect) -> Option<Grid> {
    let n = app.workspaces.len();
    if n < 2 {
        return None;
    }
    let (max_w, max_h) = WORKSPACE_CARD_MAX;
    Grid::capped(board_area(app, screen), n, max_w, max_h)
}

/// How many workspace cards sit side by side; 0 when they can't be shown.
pub fn workspace_cols(app: &App, screen: Rect) -> usize {
    workspace_grid(app, screen).map_or(0, |grid| grid.cols())
}

/// A card per workspace, above the status line.
fn draw_workspace_cards(f: &mut Frame, app: &App, selected: WorkspaceId) {
    let Some(grid) = workspace_grid(app, f.area()) else {
        return;
    };
    f.render_widget(Clear, board_area(app, f.area()));
    let at = app.workspaces.iter().position(|w| w.id == selected);
    for (i, area) in grid.cards(at.unwrap_or(0)) {
        draw_workspace_card(f, app, i, Some(i) == at, area);
    }
}

/// The card of `app.workspaces[index]`: its name, agents by state, mini-map,
/// folder and changes.
fn draw_workspace_card(f: &mut Frame, app: &App, index: usize, selected: bool, area: Rect) {
    let Some(ws) = app.workspaces.get(index) else {
        return;
    };
    let theme = app.theme();
    let border = if selected {
        theme.accent
    } else if app.waiting_in(ws.id) > 0 {
        theme.waiting
    } else {
        theme.muted
    };
    // What a border line holds between its corners.
    let room = usize::from(area.width.saturating_sub(2));
    let mark = if ws.id == app.current {
        " (current)"
    } else {
        ""
    };
    let name = format!(" {} {}", index + 1, ws.name);
    let name = truncate(&name, room.saturating_sub(width(mark) + 1));
    let title = Line::from(vec![
        Span::raw(name).fg(theme.text).bold(),
        Span::raw(mark).fg(theme.muted),
        Span::raw(" "),
    ]);
    let kinds: Vec<summary::Kind> = app
        .panes
        .iter()
        .filter(|p| p.info.workspace == ws.id)
        .map(|p| summary::kind(p.info.state, p.info.needs_attention()))
        .collect();
    // The name wins: the counts get what it leaves, but for the space after
    // them and one column of border between the two.
    let counts_room = room.saturating_sub(title.width() + 2);
    let counts =
        summary::line(&kinds, counts_room, &theme).filter(|line| line.width() <= counts_room);
    let mut block = Block::bordered()
        .border_type(if selected {
            BorderType::Thick
        } else {
            BorderType::Plain
        })
        .border_style(Style::default().fg(border))
        .title_top(title);
    if let Some(mut counts) = counts {
        counts.push_span(Span::raw(" "));
        block = block.title_top(counts.right_aligned());
    }

    let mut left = room;
    let (added, removed) = app.workspace_changes(ws.id);
    if added > 0 || removed > 0 {
        let stats = Line::from(vec![
            Span::raw(format!(" +{added}")).fg(theme.ok),
            Span::raw(format!(" −{removed} ")).fg(theme.error),
        ]);
        left = room.saturating_sub(stats.width() + 1);
        block = block.title_bottom(stats.right_aligned());
    }
    let folder = ws.cwd.as_deref().or_else(|| {
        let first = app.panes.iter().find(|p| p.info.workspace == ws.id)?;
        first.info.cwd.as_deref()
    });
    if let Some(folder) = folder
        && left > 2
    {
        let folder = truncate_start(&tilde(app.home.as_deref(), folder), left - 2);
        block = block.title_bottom(Line::from(format!(" {folder} ")).fg(theme.muted));
    }

    let inner = block.inner(area);
    f.render_widget(block, area);
    draw_minimap(f, app, ws.id, inner);
}

/// Narrowest mini-map tile that says what its agent is doing.
const MIN_DOING_WIDTH: u16 = 8;

/// What a mini-map tile says its agent is doing: its activity, else the last
/// line of its output above the input box. `None` when there is nothing to say.
fn tile_doing(entry: &PaneEntry, columns: u16, theme: &Theme) -> Option<Line<'static>> {
    let info = &entry.info;
    let (text, color) = match &info.activity {
        Some(a) => {
            let asks = matches!(a.kind, ActivityKind::Permission | ActivityKind::Question);
            let color = if asks && info.state == AgentState::Waiting {
                theme.waiting
            } else {
                theme.muted
            };
            (a.text.clone(), color)
        }
        None => {
            let screen = entry.mirror.live();
            let row = *cards::preview_rows(&screen, 1).first()?;
            let (_, cols) = screen.size();
            let text = screen.rows(0, cols.get()).nth(usize::from(row))?;
            (text, theme.muted)
        }
    };
    let text = printable(&text.replace('\n', " "));
    let text = truncate(text.trim(), usize::from(columns));
    (!text.is_empty()).then(|| Line::from(text).fg(color))
}

/// Workspace `id`'s splits at the size of `area`, a tile per pane shown, and
/// under them the glyphs of the panes in no tile.
fn draw_minimap(f: &mut Frame, app: &App, id: WorkspaceId, area: Rect) {
    let theme = app.theme();
    let Some(splits) = app.workspace_splits(id) else {
        let row = Rect {
            y: area.y + area.height / 2,
            height: area.height.min(1),
            ..area
        };
        let text = Line::from("no agents yet").fg(theme.muted).centered();
        f.render_widget(text, row);
        return;
    };
    let pane = |id| app.panes.iter().find(|p| p.info.id == id);

    let mut map = area;
    let hidden = app.workspace_hidden(id);
    if !hidden.is_empty() && area.height > 1 {
        map.height -= 1;
        let mut line = Line::from(Span::raw("+").fg(theme.muted));
        for info in hidden.iter().filter_map(|&p| pane(p)).map(|p| &p.info) {
            let (glyph, color) = sidebar_glyph(app, info);
            line.push_span(Span::raw(" "));
            line.push_span(Span::raw(glyph).fg(color));
        }
        let row = Rect {
            y: map.bottom(),
            height: 1,
            ..area
        };
        f.render_widget(line, row);
    }

    for (id, tile) in splits.areas(map) {
        let Some(entry) = pane(id).filter(|_| !tile.is_empty()) else {
            continue;
        };
        let (glyph, color) = sidebar_glyph(app, &entry.info);
        let mut line = Line::from(Span::raw(glyph).fg(color));
        let inner = if tile.width >= 3 && tile.height >= 3 {
            let block = Block::bordered().border_style(Style::default().fg(color));
            let inner = block.inner(tile);
            f.render_widget(block, tile);
            inner
        } else {
            tile
        };
        let name = format!(" {}", display_name(&entry.info));
        if line.width() + width(&name) <= usize::from(inner.width) {
            line.push_span(Span::raw(name).fg(theme.text));
        }
        let doing = Some(inner)
            .filter(|r| r.height >= 2 && r.width >= MIN_DOING_WIDTH)
            .and_then(|r| tile_doing(entry, r.width, &theme));
        let above = if doing.is_some() {
            (inner.height - 2) / 2
        } else {
            inner.height / 2
        };
        let row = Rect {
            y: inner.y + above,
            height: 1,
            ..inner
        };
        f.render_widget(line.centered(), row);
        if let Some(doing) = doing {
            let row = Rect {
                y: row.y + 1,
                ..row
            };
            f.render_widget(doing.centered(), row);
        }
    }
}

/// Whether the file view heads each workspace's rows with its name.
fn files_sectioned(rows: &[files::FileRow]) -> bool {
    rows.first().map(|r| r.workspace) != rows.last().map(|r| r.workspace)
}

/// Where the file view goes: room for its rows and section heads.
fn files_area(screen: Rect, rows: &[files::FileRow]) -> Rect {
    let heads = if files_sectioned(rows) {
        rows.chunk_by(|a, b| a.workspace == b.workspace).count()
    } else {
        0
    };
    overview_area(screen, (rows.len() + heads).max(1))
}

/// The board's part of the screen: everything above the status line.
fn board_area(app: &App, screen: Rect) -> Rect {
    let status = layout(screen, app.sidebar_cols(), app.show_bar()).status;
    Rect {
        height: status.y.saturating_sub(screen.y),
        ..screen
    }
}

/// The (column, row) of the selected card among `columns`.
fn board_position(
    app: &App,
    columns: &[Vec<PaneId>; 5],
    selected: Option<PaneId>,
) -> Option<(usize, usize)> {
    let selected = app.board_selected(selected)?;
    columns.iter().enumerate().find_map(|(c, cards)| {
        let row = cards.iter().position(|&id| id == selected)?;
        Some((c, row))
    })
}

/// The cards of the board and where each is drawn; `None` when the columns
/// don't fit.
fn board_cards(app: &App, area: Rect, selected: Option<PaneId>) -> Option<Vec<(PaneId, Rect)>> {
    let columns = app.board_columns();
    let at = board_position(app, &columns, selected);
    let lens = std::array::from_fn(|c| columns[c].len());
    let cards = board::layout(area, lens, at)?;
    Some(
        cards
            .into_iter()
            .map(|(column, row, card)| (columns[column][row], card))
            .collect(),
    )
}

/// How many agents have no card, as `3 idle, 1 exited`.
fn board_footer(app: &App) -> String {
    let (idle, exited) = app.board_quiet();
    let parts: Vec<String> = [(idle, "idle"), (exited, "exited")]
        .into_iter()
        .filter(|&(n, _)| n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
    parts.join(", ")
}

/// A line of the board's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoardRow {
    Head(Column),
    Card(PaneId),
}

/// The lines of the list the board is when its columns don't fit, and where
/// each goes: the last row of `area` is left to the footer, and the list
/// scrolls to show the selected card.
fn board_list(app: &App, area: Rect, selected: Option<PaneId>) -> Vec<(BoardRow, Rect)> {
    let rows: Vec<BoardRow> = Column::ALL
        .into_iter()
        .zip(app.board_columns())
        .filter(|(_, cards)| !cards.is_empty())
        .flat_map(|(column, cards)| {
            std::iter::once(BoardRow::Head(column)).chain(cards.into_iter().map(BoardRow::Card))
        })
        .collect();
    let height = area.height.saturating_sub(1);
    let selected = app.board_selected(selected);
    let at = rows
        .iter()
        .position(|&r| Some(r) == selected.map(BoardRow::Card));
    let first = at.map_or(0, |at| (at + 1).saturating_sub(usize::from(height)));
    rows.into_iter()
        .skip(first)
        .zip(area.y..area.y + height)
        .map(|(row, y)| {
            let line = Rect {
                y,
                height: 1,
                ..area
            };
            (row, line)
        })
        .collect()
}

/// One agent on a line of the board's list.
fn board_line(app: &App, info: &PaneInfo, room: usize) -> Line<'static> {
    let theme = app.theme();
    let (glyph, color) = sidebar_glyph(app, info);
    let name = truncate(&printable(&display_name(info)), 20);
    let head = format!(" {name:<20} {:>4}  ", state_age(info));
    let mut spans = vec![
        Span::styled(format!("  {glyph}"), Style::default().fg(color)),
        Span::raw(head),
    ];
    let mut room = room.saturating_sub(spans.iter().map(Span::width).sum());
    if let Some(pr) = pr_label(info).filter(|pr| width(pr) < room) {
        room -= width(&pr) + 1;
        spans.push(Span::raw(pr).fg(pr_color(info, &theme)));
        spans.push(Span::raw(" "));
    }
    let text = match &info.activity {
        Some(a) => Some(&a.text),
        None => info.branch.as_ref(),
    };
    if let Some(text) = text {
        spans.push(Span::raw(truncate(&printable(text), room)).fg(theme.muted));
    }
    Line::from(spans)
}

/// Every agent with something to show, in the column its work stands at.
fn draw_board(f: &mut Frame, app: &App, selected: Option<PaneId>) {
    let theme = app.theme();
    let area = board_area(app, f.area());
    f.render_widget(Clear, area);
    match board_cards(app, area, selected) {
        Some(cards) => draw_board_columns(f, app, area, selected, cards),
        None => draw_board_list(f, app, area, selected),
    }
    if app.board_selected(selected).is_none() {
        // Below the headings, when there are any.
        let row = Rect {
            y: area.y + 2,
            height: 1,
            ..area
        };
        let empty = Line::from("No agents on the board").fg(theme.muted);
        f.render_widget(empty.centered(), row.intersection(area));
    }
    let footer = Rect {
        y: area.bottom().saturating_sub(1),
        height: 1,
        ..area
    };
    let text = format!(" {}", board_footer(app));
    f.render_widget(Line::from(text).fg(theme.muted), footer.intersection(area));
}

fn draw_board_columns(
    f: &mut Frame,
    app: &App,
    area: Rect,
    selected: Option<PaneId>,
    cards: Vec<(PaneId, Rect)>,
) {
    let theme = app.theme();
    let columns = app.board_columns();
    let selected = app.board_selected(selected);
    for (c, column) in Column::ALL.into_iter().enumerate() {
        let place = board::column_area(area, c);
        let heading = format!(" {} {}", column.title(), columns[c].len());
        let heading = Line::from(heading).fg(theme.text).bold();
        f.render_widget(heading, Rect { height: 1, ..place });
        let shown = cards.iter().filter(|(id, _)| columns[c].contains(id));
        let (count, bottom) = shown.fold((0, place.y + 1), |(n, y), (_, card)| {
            (n + 1, y.max(card.bottom()))
        });
        let more = columns[c].len() - count;
        if more > 0 {
            let row = Rect {
                y: bottom,
                height: 1,
                ..place
            };
            f.render_widget(Line::from(format!(" +{more} more")).fg(theme.muted), row);
        }
    }
    for (id, card) in cards {
        if let Some(entry) = app.panes.iter().find(|p| p.info.id == id) {
            draw_board_card(f, app, &entry.info, selected == Some(id), card);
        }
    }
}

fn draw_board_list(f: &mut Frame, app: &App, area: Rect, selected: Option<PaneId>) {
    let theme = app.theme();
    let columns = app.board_columns();
    let selected = app.board_selected(selected);
    for (row, place) in board_list(app, area, selected) {
        match row {
            BoardRow::Head(column) => {
                let count = columns[column as usize].len();
                let heading = format!(" {} {count}", column.title());
                f.render_widget(Line::from(heading).fg(theme.text).bold(), place);
            }
            BoardRow::Card(id) => {
                let Some(entry) = app.panes.iter().find(|p| p.info.id == id) else {
                    continue;
                };
                let mut line = board_line(app, &entry.info, usize::from(place.width));
                if selected == Some(id) {
                    line = line.bg(theme.selection).bold();
                }
                f.render_widget(line, place);
            }
        }
    }
}

/// One card: name and age on the top border, what the agent does and where its
/// work is inside, and its workspace below when there are several.
fn draw_board_card(f: &mut Frame, app: &App, info: &PaneInfo, selected: bool, area: Rect) {
    let theme = app.theme();
    let (glyph, color) = sidebar_glyph(app, info);
    let (border, kind) = if selected {
        (theme.accent, BorderType::Thick)
    } else {
        (theme.border, BorderType::Plain)
    };
    let mut block = Block::bordered()
        .border_type(kind)
        .border_style(Style::default().fg(border));
    let room = usize::from(area.width.saturating_sub(2));
    let age = state_age(info);
    let age = if age.is_empty() {
        age
    } else {
        format!(" {age} ")
    };
    let name = printable(&display_name(info));
    let name = truncate(&name, room.saturating_sub(4 + width(&age)));
    let title = Line::from(vec![
        Span::styled(format!(" {glyph} "), Style::default().fg(color)),
        Span::raw(name).fg(theme.text).bold(),
        Span::raw(" "),
    ]);
    block = block
        .title_top(title)
        .title_top(Line::from(age).fg(theme.muted).right_aligned());
    if app.workspaces.len() > 1
        && let Some(w) = app.workspaces.iter().find(|w| w.id == info.workspace)
    {
        let name = truncate(&printable(&w.name), room.saturating_sub(2));
        block = block.title_bottom(Line::from(format!(" {name} ")).fg(theme.muted));
    }
    let inner = block.inner(area);
    f.render_widget(block, area);

    let room = usize::from(inner.width);
    let activity = info.activity.as_ref().map_or_else(Line::default, |a| {
        let color = if a.kind == octo_protocol::ActivityKind::Permission {
            theme.waiting
        } else {
            theme.muted
        };
        Line::from(truncate(&printable(&a.text), room)).fg(color)
    });
    let mut stats = Vec::new();
    if let Some(c) = info.changes.filter(|c| c.insertions > 0 || c.deletions > 0) {
        stats.push(Span::raw(format!(" +{}", c.insertions)).fg(theme.ok));
        stats.push(Span::raw(format!(" −{}", c.deletions)).fg(theme.error));
    }
    let left = room.saturating_sub(stats.iter().map(Span::width).sum());
    let place = match pr_label(info) {
        Some(pr) => Some(Span::raw(truncate(&pr, left)).fg(pr_color(info, &theme))),
        None => info
            .branch
            .as_ref()
            .map(|b| Span::raw(truncate_start(&printable(b), left)).fg(theme.muted)),
    };
    let mut work: Vec<Span> = place.into_iter().collect();
    work.extend(stats);
    f.render_widget(Paragraph::new(vec![activity, Line::from(work)]), inner);
}

/// The files being changed, who changed each and how long ago.
fn draw_files(f: &mut Frame, app: &App, selected: usize) {
    let theme = app.theme();
    let rows = app.file_rows();
    let area = files_area(f.area(), &rows);
    let block = overlay_block(&theme).title(" files ");
    f.render_widget(Clear, area);
    if rows.is_empty() {
        let empty = Paragraph::new(" No files changed yet").fg(theme.muted);
        f.render_widget(empty.block(block), area);
        return;
    }
    let inner_width = usize::from(area.width.saturating_sub(2));
    let now = octo_protocol::now_ms();
    let sectioned = files_sectioned(&rows);
    let selected = selected.min(rows.len() - 1);
    let mut items = Vec::new();
    let mut highlighted = 0;
    let mut workspace = None;
    for (i, row) in rows.iter().enumerate() {
        if sectioned && workspace != Some(row.workspace) {
            workspace = Some(row.workspace);
            let name = app
                .workspaces
                .iter()
                .find(|w| w.id == row.workspace)
                .map_or_else(String::new, |w| printable(&w.name));
            let name = truncate(&name, inner_width.saturating_sub(1));
            items.push(ListItem::new(format!(" {name}").fg(theme.muted).bold()));
        }
        if i == selected {
            highlighted = items.len();
        }

        let age = match row.last {
            Some(at) => age_label(at, now),
            None => "changed".to_owned(),
        };
        // The names get at most half the row; the path has the rest.
        let mut room = inner_width / 2;
        let mut agents = Vec::new();
        for &(id, _) in &row.agents {
            let Some(p) = app.panes.iter().find(|p| p.info.id == id) else {
                continue;
            };
            if room < 3 {
                break;
            }
            let name = truncate(&printable(&display_name(&p.info)), room - 2);
            room = room.saturating_sub(width(&name) + 2);
            let (_, color) = state_glyph(p.info.state, app.frame, &theme);
            agents.push(Span::raw("  "));
            agents.push(Span::styled(name, Style::default().fg(color)));
        }
        let used = 3 + agents.iter().map(Span::width).sum::<usize>() + 2 + 7 + 1;
        let path_width = inner_width.saturating_sub(used);
        let path = truncate_start(&printable(&row.path), path_width);
        let pad = " ".repeat(path_width.saturating_sub(width(&path)));

        let mark = if row.shared { " ⚠ " } else { "   " };
        let mut spans = vec![Span::raw(mark).fg(theme.warn), Span::raw(path + &pad)];
        spans.extend(agents);
        spans.push(Span::raw(format!("  {age:>7}")).fg(theme.muted));
        items.push(ListItem::new(Line::from(spans)));
    }
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(theme.selection).bold());
    let mut state = ListState::default().with_selected(Some(highlighted));
    f.render_stateful_widget(list, area, &mut state);
}

/// What each agent did while no client was attached: its name, then a dimmed
/// line per thing that happened.
fn draw_away(f: &mut Frame, app: &App, selected: usize) {
    let theme = app.theme();
    let rows = app.away_rows();
    let height: usize = rows.iter().map(|r| 1 + r.lines.len()).sum();
    let area = overview_area(f.area(), height.max(1));
    let title = match &app.away {
        Some(d) => {
            let age = age_label(d.since, d.since.saturating_add(d.away_ms));
            format!(" While you were away · {age} ")
        }
        None => " While you were away ".to_owned(),
    };
    let block = overlay_block(&theme)
        .title(title)
        .title_bottom(Line::from(" Enter go · Esc close ").fg(theme.muted));
    f.render_widget(Clear, area);
    if rows.is_empty() {
        let empty = Paragraph::new(" Nothing new").fg(theme.muted);
        f.render_widget(empty.block(block), area);
        return;
    }
    let inner_width = usize::from(area.width.saturating_sub(2));
    let items: Vec<ListItem> = rows
        .iter()
        .map(|row| {
            let info = app.panes.iter().find(|p| p.info.id == row.pane);
            let icon = info.and_then(|p| profile_icon(app, &p.info));
            let mut head = vec![Span::raw(" ")];
            head.extend(icon);
            let room = inner_width.saturating_sub(head.iter().map(Span::width).sum());
            head.push(Span::raw(truncate(&printable(&row.name), room)).bold());
            let details = row.lines.iter().map(|line| {
                let text = truncate(&printable(line), inner_width.saturating_sub(3));
                Line::from(format!("   {text}")).fg(theme.muted)
            });
            let lines: Vec<Line> = std::iter::once(Line::from(head)).chain(details).collect();
            ListItem::new(lines)
        })
        .collect();
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(theme.selection).bold());
    let mut state = ListState::default().with_selected(Some(selected.min(rows.len() - 1)));
    f.render_stateful_widget(list, area, &mut state);
}

/// The most file names a card's overlap warning spells out.
const CARD_FILES: usize = 2;

/// Which agent shares the most changed files with the pane, and some of them.
fn overlap_warning(app: &App, info: &PaneInfo) -> Option<String> {
    let mut peers: Vec<_> = info
        .overlaps
        .iter()
        .filter_map(|o| {
            let peer = app.panes.iter().find(|p| p.info.id == o.pane)?;
            Some((o, peer))
        })
        .collect();
    peers.sort_by_key(|(o, _)| Reverse(o.total));
    let (overlap, peer) = peers.first()?;
    let shown: Vec<&str> = overlap
        .files
        .iter()
        .take(CARD_FILES)
        .map(String::as_str)
        .collect();
    let mut text = format!("⚠ {}: {}", display_name(&peer.info), shown.join(", "));
    let more = (overlap.total as usize).saturating_sub(shown.len());
    if more > 0 {
        text.push_str(&format!(" +{more}"));
    }
    match peers.len() - 1 {
        0 => {}
        1 => text.push_str(", +1 agent"),
        n => text.push_str(&format!(", +{n} agents")),
    }
    Some(printable(&text))
}

/// One agent: its name and state on the top border, what it is doing and its
/// changes on the bottom one, the end of its screen inside.
fn draw_card(f: &mut Frame, app: &App, entry: &PaneEntry, selected: bool, area: Rect) {
    let theme = app.theme();
    let info = &entry.info;
    let (glyph, color) = state_glyph(info.state, app.frame, &theme);
    let pulse = entry
        .pulse_amount(app.frame)
        .filter(|_| !selected)
        .map(|(kind, _)| theme.pulse_color(kind));
    let border = if selected {
        theme.accent
    } else if let Some(color) = pulse {
        color
    } else if info.state == AgentState::Waiting {
        theme.waiting
    } else {
        theme.border
    };
    let mut block = Block::bordered()
        .border_type(if selected || pulse.is_some() {
            BorderType::Thick
        } else {
            BorderType::Plain
        })
        .border_style(Style::default().fg(border));
    // What a border line holds between its corners.
    let room = usize::from(area.width.saturating_sub(2));

    let icon = profile_icon(app, info);
    let icon_width = icon.as_ref().map_or(0, Span::width);
    let name = truncate(&display_name(info), room.saturating_sub(4 + icon_width));
    let mut title = Line::from(Span::styled(
        format!(" {glyph} "),
        Style::default().fg(color),
    ));
    title.spans.extend(icon);
    title.push_span(Span::raw(name).fg(theme.text).bold());
    title.push_span(Span::raw(" "));
    let age = state_age(info);
    let gap = if age.is_empty() { "" } else { " " };
    let state = format!(" {}{gap}{age} ", info.state.label());
    // One column of border stays between the two.
    if title.width() + width(&state) < room {
        block = block.title_top(Line::from(state).fg(color).right_aligned());
    }
    block = block.title_top(title);

    let mut left = room;
    let mut stats = Line::default();
    if let Some(c) = info.changes.filter(|c| c.insertions > 0 || c.deletions > 0) {
        stats.push_span(Span::raw(format!(" +{}", c.insertions)).fg(theme.ok));
        stats.push_span(Span::raw(format!(" −{} ", c.deletions)).fg(theme.error));
    }
    if let Some(pr) = pr_or_issue_label(info) {
        // The stats win over the number when both don't fit.
        let gap = if stats.spans.is_empty() { " " } else { "" };
        let number = Span::raw(format!(" {pr}{gap}")).fg(pr_color(info, &theme));
        if stats.width() + number.width() <= room {
            stats.spans.insert(0, number);
        }
    }
    // The changes and the PR win over the gauge.
    if let Some(u) = &info.usage {
        let empty = stats.spans.is_empty();
        let pad = 1 + usize::from(empty);
        let gauge = usage::gauge(u, room.saturating_sub(stats.width() + pad), &theme);
        if !gauge.is_empty() {
            if empty {
                stats.push_span(Span::raw(" "));
            }
            stats.spans.extend(gauge);
            stats.push_span(Span::raw(" "));
        }
    }
    if !stats.spans.is_empty() && stats.width() <= room {
        left = room.saturating_sub(stats.width() + 1);
        block = block.title_bottom(stats.right_aligned());
    }
    let mut text_room = left.saturating_sub(2);
    // The counts go first; the text gets what is left.
    let queued = queue_badge(info).filter(|b| width(b) <= text_room);
    if let Some(queued) = &queued {
        text_room = text_room.saturating_sub(width(queued) + 1);
    }
    let badge = subagents::badge(info.subagents.len()).filter(|b| width(b) <= text_room);
    if let Some(badge) = &badge {
        text_room = text_room.saturating_sub(width(badge) + 1);
    }
    let detail = match &info.activity {
        Some(a) => {
            let color = if a.kind == octo_protocol::ActivityKind::Permission {
                theme.waiting
            } else {
                theme.muted
            };
            Some((truncate(&a.text, text_room), color))
        }
        None => info
            .branch
            .as_ref()
            .or(info.cwd.as_ref())
            .map(|p| (truncate_start(p, text_room), theme.muted)),
    };
    let mut foot = Line::default();
    if let Some(queued) = queued {
        foot.push_span(Span::raw(format!(" {queued}")).fg(theme.accent));
    }
    if let Some(badge) = badge {
        foot.push_span(Span::raw(format!(" {badge}")).fg(theme.working));
    }
    if let Some((text, color)) = detail.filter(|(text, _)| !text.is_empty()) {
        foot.push_span(Span::raw(format!(" {text}")).fg(color));
    }
    if !foot.spans.is_empty() {
        foot.push_span(Span::raw(" "));
        block = block.title_bottom(foot);
    }

    let mut inner = block.inner(area);
    f.render_widget(block, area);
    // The todo list gets the last row inside, right above the detail.
    if let Some(todos) = info.todos.as_ref().filter(|_| inner.height >= 2) {
        let [rest, row] =
            Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
        let line = Line::from(todo::spans(todos, usize::from(row.width), &theme));
        f.render_widget(Paragraph::new(line), row);
        inner = rest;
    }
    if let Some(reply) = app.reply.as_ref().filter(|r| r.pane == info.id) {
        let [preview, foot] =
            Layout::vertical([Constraint::Min(0), Constraint::Length(2)]).areas(inner);
        draw_card_reply(f, app, reply.kind, foot);
        inner = preview;
    } else {
        if let Some(warning) = overlap_warning(app, info).filter(|_| inner.height >= 4) {
            let [preview, foot] =
                Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
            let line = Line::from(truncate(&warning, usize::from(foot.width))).fg(theme.warn);
            f.render_widget(Paragraph::new(line), foot);
            inner = preview;
        }
        if let Some(next) = info.queued.first().filter(|_| inner.height >= 4) {
            let [preview, foot] =
                Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
            let text = format!("✉ {}", printable(&next.replace('\n', " ")));
            let line = Line::from(truncate(&text, usize::from(foot.width)))
                .fg(theme.muted)
                .add_modifier(Modifier::DIM);
            f.render_widget(Paragraph::new(line), foot);
            inner = preview;
        }
    }
    let screen = entry.mirror.live();
    let rows = cards::preview_rows(&screen, inner.height);
    f.render_widget(TermView::new(&screen).rows(&rows), inner);
}

/// The index of `selected` in the navigator and the first row shown when only
/// `height` fit. Used for both drawing and hit-testing.
fn navigator_scroll(rows: &[NavRow], selected: NavRow, height: u16) -> (usize, usize) {
    let at = rows.iter().position(|&r| r == selected).unwrap_or(0);
    (at, (at + 1).saturating_sub(usize::from(height)))
}

/// Every workspace with its panes below it.
fn draw_navigator(f: &mut Frame, app: &App, selected: NavRow) {
    let rows = app.navigator_rows();
    let area = overview_area(f.area(), rows.len());
    let block = overlay_block(&app.theme()).title(" go to ");
    let inner = block.inner(area);
    let width = usize::from(inner.width);

    let items: Vec<ListItem> = rows
        .iter()
        .map(|&row| {
            ListItem::new(match row {
                NavRow::Workspace(id) => navigator_workspace(app, id),
                NavRow::Pane(id) => navigator_pane(app, id, width),
            })
        })
        .collect();
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(app.theme().selection).bold());
    let (at, offset) = navigator_scroll(&rows, selected, inner.height);
    let mut state = ListState::default()
        .with_offset(offset)
        .with_selected(Some(at));
    f.render_widget(Clear, area);
    f.render_stateful_widget(list, area, &mut state);
}

fn navigator_workspace(app: &App, id: WorkspaceId) -> Line<'static> {
    let Some((i, ws)) = app.workspaces.iter().enumerate().find(|(_, w)| w.id == id) else {
        return Line::default();
    };
    let (label, _) = bar_label(app, i + 1, ws, usize::MAX);
    let mut spans = vec![Span::raw(label).fg(app.theme().accent).bold()];
    if id == app.current {
        spans.push(Span::raw("(current) ").fg(app.theme().muted));
    }
    if !app.panes.iter().any(|p| p.info.workspace == id) {
        spans.push(Span::raw("(empty)").fg(app.theme().muted));
    }
    Line::from(spans)
}

fn navigator_pane(app: &App, id: PaneId, width: usize) -> Line<'static> {
    let Some(p) = app.panes.iter().find(|p| p.info.id == id) else {
        return Line::default();
    };
    let (glyph, color) = state_glyph(p.info.state, app.frame, &app.theme());
    let name = format!("{:<20}", truncate(&display_name(&p.info), 20));
    let state = format!(" {:<9} ", p.info.state.label());
    // What tells panes of the same name apart: what it's doing, or its title.
    let detail = p
        .info
        .activity
        .as_ref()
        .map(|a| a.text.clone())
        .or_else(|| p.info.title.clone())
        .or_else(|| p.mirror.last_line())
        .unwrap_or_default();
    let used = 6 + name.chars().count() + state.chars().count();
    Line::from(vec![
        Span::styled(format!("    {glyph} "), Style::default().fg(color)),
        Span::raw(name),
        Span::styled(state, Style::default().fg(color)),
        Span::raw(truncate(&detail, width.saturating_sub(used))).fg(app.theme().muted),
    ])
}

/// Columns of blank space between the help screen's two columns.
const HELP_GAP: u16 = 3;
/// The narrowest inner width that fits two help columns.
const HELP_TWO_COLUMNS: u16 = 72;

/// Where the help screen goes: centered above the status line.
fn help_area(screen: Rect) -> Rect {
    let above = screen.height.saturating_sub(1);
    let width = screen.width.min(96);
    // Tall enough for two columns, which is all a wide screen needs.
    let inner = width.saturating_sub(2);
    let rows = help_split(help::sections(&Prefix::default(), true), inner)
        .iter()
        .map(|column| help_height(column))
        .max()
        .unwrap_or(0);
    let height = u16::try_from(rows + 2).unwrap_or(u16::MAX).min(above);
    Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (above - height) / 2,
        width,
        height,
    )
}

/// The rows a column of sections takes: each has a title, and a blank line
/// separates it from the next.
fn help_height(column: &[help::Section]) -> usize {
    let rows: usize = column.iter().map(|s| s.rows.len() + 2).sum();
    rows.saturating_sub(1)
}

/// The sections of each column, in reading order and as even as they go.
fn help_split(mut sections: Vec<help::Section>, inner_width: u16) -> Vec<Vec<help::Section>> {
    if inner_width < HELP_TWO_COLUMNS {
        return vec![sections];
    }
    let at = (1..sections.len())
        .min_by_key(|&at| help_height(&sections[..at]).max(help_height(&sections[at..])))
        .unwrap_or(sections.len());
    let rest = sections.split_off(at);
    vec![sections, rest]
}

/// How far the help screen scrolls on `screen`, and the rows of a page.
pub fn help_bounds(app: &App, screen: Rect) -> (usize, usize) {
    let inner = Block::bordered().inner(help_area(screen));
    let rows = help_split(help::sections(&app.prefix, true), inner.width)
        .iter()
        .map(|column| help_height(column))
        .max()
        .unwrap_or(0);
    let visible = usize::from(inner.height);
    (rows.saturating_sub(visible), visible.max(1))
}

/// A key drawn as a chip.
fn keycap(key: &str, theme: &Theme) -> Span<'static> {
    Span::styled(
        format!(" {key} "),
        Style::default()
            .bg(theme.surface_focused)
            .fg(theme.text)
            .bold(),
    )
}

fn help_column(sections: &[help::Section], theme: &Theme) -> Vec<Line<'static>> {
    let key_width = sections
        .iter()
        .flat_map(|s| &s.rows)
        .map(|(key, _)| width(key))
        .max()
        .unwrap_or(0);
    let mut lines = Vec::new();
    for section in sections {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.push(Line::from(section.title).fg(theme.accent).bold());
        lines.extend(section.rows.iter().map(|(key, what)| {
            let pad = " ".repeat(key_width - width(key) + 1);
            Line::from(vec![
                keycap(key, theme),
                Span::raw(pad),
                Span::styled(*what, Style::default().fg(theme.muted)),
            ])
        }));
    }
    lines
}

/// The versions and the theme in use.
fn help_footer(app: &App) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let theme = Theme::presets()
        .find(|(_, preset)| *preset == app.saved_theme)
        .map_or("custom", |(name, _)| name);
    let mut footer = format!(" octo {version} · theme {theme}");
    if app.server_version != version {
        footer.push_str(&format!(" · server {}", app.server_version));
    }
    footer.push(' ');
    footer
}

fn draw_help(f: &mut Frame, app: &App, scroll: usize) {
    let theme = app.theme();
    let area = help_area(f.area());
    let block = overlay_block(&theme)
        .title(" help ")
        .title_bottom(Line::from(help_footer(app)).fg(theme.muted));
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    let scroll = scroll.min(help_bounds(app, f.area()).0);
    let scroll = u16::try_from(scroll).unwrap_or(u16::MAX);
    let columns = help_split(help::sections(&app.prefix, true), inner.width);
    let areas = Layout::horizontal(vec![Constraint::Fill(1); columns.len()])
        .spacing(HELP_GAP)
        .split(inner.inner(Margin::new(1, 0)));
    for (sections, &column) in columns.iter().zip(areas.iter()) {
        let lines = help_column(sections, &theme);
        f.render_widget(Paragraph::new(lines).scroll((scroll, 0)), column);
    }
}

/// Where the palette goes: centered above the status line. Its size depends
/// only on the screen's, so it doesn't jump while typing.
fn palette_area(screen: Rect) -> Rect {
    let above = screen.height.saturating_sub(1);
    let width = screen.width.min(64);
    let height = above.min(20);
    Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (above - height) / 2,
        width,
        height,
    )
}

/// The palette's input line and the list below it, inside its border.
fn palette_parts(area: Rect) -> (Rect, Rect) {
    let inner = Block::bordered().inner(area);
    let [input, list] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    (input, list)
}

/// The line of `selected` and the first line shown when only `height` fit.
/// Scrolling only as far as the selection needs keeps the heading above a
/// group's first row in view. Used for both drawing and hit-testing.
fn palette_scroll(
    lines: &[PaletteLine],
    selected: Option<PaletteRow>,
    height: u16,
) -> (Option<usize>, usize) {
    let at = selected.and_then(|row| lines.iter().position(|&l| l == PaletteLine::Row(row)));
    let offset = at.map_or(0, |at| (at + 1).saturating_sub(usize::from(height)));
    (at, offset)
}

/// The issue picker, where the palette would be.
fn draw_issues(f: &mut Frame, app: &App) {
    let Some(picker) = &app.issues else {
        return;
    };
    let theme = app.theme();
    let area = palette_area(f.area());
    let block = overlay_block(&theme)
        .title(" issues ")
        .title_bottom(" space choose · enter start · esc close ");
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    picker.draw(f, inner, &theme);
}

fn draw_palette(f: &mut Frame, app: &App, selected: Option<PaletteRow>) {
    let theme = app.theme();
    let area = palette_area(f.area());
    let (input, list) = palette_parts(area);
    f.render_widget(Clear, area);
    f.render_widget(overlay_block(&theme).title(" palette "), area);
    let room = usize::from(input.width).saturating_sub(2);
    let typed = format!(" {}▏", truncate_start(&app.input, room));
    f.render_widget(Paragraph::new(typed), input);

    let lines = app.palette_lines();
    if lines.is_empty() {
        f.render_widget(Paragraph::new(" no matches").fg(theme.muted), list);
        return;
    }
    let width = usize::from(list.width);
    let items: Vec<ListItem> = lines
        .iter()
        .map(|&line| {
            ListItem::new(match line {
                PaletteLine::Heading(title) => {
                    Line::from(format!(" {title}")).fg(theme.muted).bold()
                }
                PaletteLine::Row(PaletteRow::Pane(id)) => palette_pane(app, id, width),
                PaletteLine::Row(PaletteRow::Workspace(id)) => {
                    let mut line = navigator_workspace(app, id);
                    line.spans.insert(0, Span::raw("  "));
                    line
                }
                PaletteLine::Row(PaletteRow::Command(c)) => palette_command(c, &theme, width),
            })
        })
        .collect();
    let (at, offset) = palette_scroll(&lines, selected, list.height);
    let mut state = ListState::default().with_offset(offset).with_selected(at);
    let widget = List::new(items).highlight_style(Style::default().bg(theme.selection).bold());
    f.render_stateful_widget(widget, list, &mut state);
}

fn palette_pane(app: &App, id: PaneId, width: usize) -> Line<'static> {
    let Some(p) = app.panes.iter().find(|p| p.info.id == id) else {
        return Line::default();
    };
    let theme = app.theme();
    let (glyph, color) = state_glyph(p.info.state, app.frame, &theme);
    let name = truncate(&display_name(&p.info), 20);
    let pad = " ".repeat(20usize.saturating_sub(self::width(&name)));
    let state = format!(" {:<9} ", p.info.state.label());
    let used = 4 + 20 + self::width(&state);
    let workspace = app
        .workspaces
        .iter()
        .find(|w| w.id == p.info.workspace)
        .map_or("", |w| w.name.as_str());
    Line::from(vec![
        Span::styled(format!("  {glyph} "), Style::default().fg(color)),
        Span::raw(format!("{name}{pad}")),
        Span::styled(state, Style::default().fg(color)),
        Span::raw(truncate(workspace, width.saturating_sub(used))).fg(theme.muted),
    ])
}

/// A command's title, with its prefix key at the right edge.
fn palette_command(command: Command, theme: &Theme, width: usize) -> Line<'static> {
    let title = truncate(command.title(), width.saturating_sub(5));
    let key = command.key().map(String::from).unwrap_or_default();
    let gap = width.saturating_sub(4 + self::width(&title));
    Line::from(vec![
        Span::raw(format!("  {title}{}", " ".repeat(gap))),
        Span::styled(key, Style::default().fg(theme.accent).bold()),
    ])
}

#[cfg(test)]
mod tests {
    use octo_client::Welcome;
    use octo_protocol::{PaneId, PrStatus, ServerMsg};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::*;
    use crate::app::{Action, CatchUpView, Launch, PrPreview, SIDEBAR_MAX, SIDEBAR_MIN};
    use crate::split::Splits;
    use octo_protocol::CatchUp;
    use octo_protocol::{RepoInfo, WebStatus};
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    fn sidebar_rows_of(app: &App, height: u16) -> Vec<String> {
        let mut term = Terminal::new(TestBackend::new(110, height)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        (0..height).map(|y| sidebar_line(&term, y)).collect()
    }

    fn summary_of(rows: &[String]) -> Option<&String> {
        rows.iter()
            .find(|r| r.contains(" idle") || r.contains(" working"))
    }

    #[test]
    fn sidebar_summary_counts_the_states() {
        let mut app = many(2);
        app.panes[0].info.state = AgentState::Working;
        app.panes[1].info.state = AgentState::Waiting;
        let rows = sidebar_rows_of(&app, 40);
        // On the last row of the sidebar (the status bar is below), under a blank one.
        assert!(rows[38].contains("● 1 waiting"), "{rows:?}");
        assert!(rows[38].contains("● 1 working"), "{rows:?}");
        assert!(rows[37].trim().is_empty(), "{rows:?}");
    }

    #[test]
    fn sidebar_summary_shows_with_room_and_hides_without() {
        assert!(summary_of(&sidebar_rows_of(&many(2), 40)).is_some());
        assert!(summary_of(&sidebar_rows_of(&many(2), 6)).is_none());
        assert!(summary_of(&sidebar_rows_of(&many(0), 40)).is_none());
        // The rail has no room for it.
        let mut term = Terminal::new(TestBackend::new(50, 40)).unwrap();
        let app = many(2);
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(!(0..40).any(|y| row_text(&term, y).contains("● 2 idle")));
    }

    #[test]
    fn sidebar_summary_colors_the_waiting_dot() {
        let mut app = many(2);
        app.panes[1].info.state = AgentState::Waiting;
        let mut term = Terminal::new(TestBackend::new(110, 40)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let buf = term.backend().buffer();
        let waiting = app.theme().waiting;
        let found = (0..29).any(|x| buf[(x, 38)].symbol() == "●" && buf[(x, 38)].fg == waiting);
        assert!(found);
    }

    #[test]
    fn summary_area_needs_the_free_rows() {
        let inner = Rect::new(2, 3, 29, 20);
        let row = |bottom: u16| (SidebarRow::Pane(PaneId(1)), Rect::new(2, 3, 29, bottom - 3));
        // The bottom row, as wide as the sidebar.
        let area = summary_area(&[], inner).unwrap();
        assert_eq!(
            area,
            Rect::new(2, 23 - summary::HEIGHT, 29, summary::HEIGHT)
        );
        // Exactly the height plus a blank row is enough; one less is not.
        let fits = 23 - summary::HEIGHT - 1;
        assert!(summary_area(&[row(fits)], inner).is_some());
        assert!(summary_area(&[row(fits + 1)], inner).is_none());
    }

    #[test]
    fn layout_slims_sidebar_when_narrow() {
        let at = |width, wide: bool| {
            let sidebar = wide.then_some(SIDEBAR_WIDTH);
            layout(Rect::new(0, 0, width, 40), sidebar, false)
        };
        let wide = at(120, true);
        assert!(wide.sidebar.is_some() && wide.rail.is_none());
        assert_eq!(wide.term_size(), Size { rows: 38, cols: 90 });
        for areas in [at(120, false), at(50, true), at(50, false)] {
            assert!(areas.sidebar.is_none());
            assert_eq!(areas.rail.map(|r| r.width), Some(RAIL_WIDTH));
            assert_eq!(areas.main.x, RAIL_WIDTH);
        }
        for wide in [true, false] {
            let none = at(44, wide);
            assert!(none.sidebar.is_none() && none.rail.is_none());
            assert_eq!(none.main.width, 44);
        }
    }

    #[test]
    fn layout_uses_the_sidebar_width() {
        let at = |width, sidebar| layout(Rect::new(0, 0, width, 40), Some(sidebar), false);
        assert_eq!(at(120, 45).sidebar.map(|r| r.width), Some(45));
        assert_eq!(at(120, 45).main.width, 75);
        // A small terminal keeps room for the panes.
        assert_eq!(at(90, 80).sidebar.map(|r| r.width), Some(50));
        for sidebar in [SIDEBAR_MIN, SIDEBAR_MAX] {
            let narrow = at(69, sidebar);
            assert!(narrow.sidebar.is_none() && narrow.rail.is_some());
        }
    }

    #[test]
    fn truncate_ascii_and_tiny_widths() {
        assert_eq!(truncate("main", 4), "main");
        assert_eq!(truncate("feature", 4), "fea…");
        assert_eq!(truncate("feature", 1), "…");
        assert_eq!(truncate("feature", 0), "");
        assert_eq!(truncate_start("feature", 4), "…ure");
        assert_eq!(truncate_start("feature", 1), "…");
        assert_eq!(truncate_start("feature", 0), "");
        assert_eq!(truncate_start("main", 4), "main");
    }

    #[test]
    fn truncate_counts_columns_of_wide_chars() {
        assert_eq!(truncate("修正する", 8), "修正する");
        assert_eq!(truncate("修正する", 5), "修正…");
        assert_eq!(truncate("修正する", 4), "修…");
        assert_eq!(truncate_start("修正する", 4), "…る");
        for max in 0..10 {
            assert!(width(&truncate("a⚠️修b", max)) <= max);
            assert!(width(&truncate_start("a⚠️修b", max)) <= max);
        }
    }

    #[test]
    fn draws_sidebar_and_status() {
        let app = App::new(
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
                    state: AgentState::Waiting,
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
                }],
                profiles: vec!["claude".into()],
                away: None,
            },
            None,
            Prefix::default(),
            true,
        );
        let mut term = Terminal::new(TestBackend::new(100, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let text: String = term
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("claude"));
        assert!(text.contains("waiting"));
        assert!(text.contains("1 waiting"));
    }

    #[test]
    fn phone_view_shows_the_code_only_where_it_fits() {
        let url = "http://192.168.100.200:7878/pair?c=0123456789abcdef0123456789abcdef";
        let pair = |url: &str, alt: Option<&str>| {
            Some(octo_protocol::WebPairCode {
                url: url.into(),
                alt_url: alt.map(Into::into),
                reply: false,
                expires_ms: now_ms() + 3_600_000,
            })
        };
        let mut app = worktree_app(AgentState::Idle, 1);
        app.mode = Mode::PhoneView;
        let off = draw_at(&app, 80, 24);
        assert!(off.contains("phone view: off"), "{off}");
        assert!(off.contains("t toggle"), "{off}");

        app.on_server(ServerMsg::Web(WebStatus {
            enabled: true,
            url: Some(url.into()),
            pair: pair(url, None),
            reply: true,
            ..Default::default()
        }));
        let on = draw_at(&app, 80, 26);
        assert!(on.contains("phone view: on"), "{on}");
        assert!(on.contains(url), "{on}");
        assert!(on.contains("█▀▀▀▀▀█"), "{on}");

        let short = draw_at(&app, 80, 15);
        assert!(short.contains(url), "{short}");
        assert!(!short.contains("█▀▀▀▀▀█"), "{short}");

        // A narrow screen wraps the address instead of cutting it.
        let narrow = draw_at(&app, 30, 24);
        assert!(!narrow.contains("█▀▀▀▀▀█"), "{narrow}");
        assert!(narrow.contains("0123456789"), "{narrow}");
        assert!(narrow.contains("abcdef"), "{narrow}");

        app.on_server(ServerMsg::Web(WebStatus {
            enabled: false,
            url: None,
            alt_url: None,
            error: Some("cannot listen on 0.0.0.0:7878".into()),
            ..Default::default()
        }));
        let failed = draw_at(&app, 80, 24);
        assert!(failed.contains("cannot listen on"), "{failed}");

        app.on_server(ServerMsg::Web(WebStatus {
            enabled: true,
            url: Some(url.into()),
            alt_url: Some("http://192.168.1.5:7878/pair?c=zz".into()),
            pair: pair(url, Some("http://192.168.1.5:7878/pair?c=zz")),
            reply: true,
            ..Default::default()
        }));
        let both = draw_at(&app, 80, 32);
        assert!(both.contains("on the same Wi-Fi:"), "{both}");
        assert!(both.contains("192.168.1.5"), "{both}");
        assert!(both.contains("█▀▀▀▀▀█"), "{both}");
    }

    /// An app with one pane that has a worktree.
    fn stat(insertions: u32, deletions: u32) -> DiffStat {
        DiffStat {
            files: 1,
            insertions,
            deletions,
        }
    }

    #[test]
    fn ratio_blocks_splits_by_share() {
        assert_eq!(ratio_blocks(stat(5, 0)), 5);
        assert_eq!(ratio_blocks(stat(0, 5)), 0);
        assert_eq!(ratio_blocks(stat(1, 1000)), 1);
        assert_eq!(ratio_blocks(stat(1000, 1)), 4);
        assert_eq!(ratio_blocks(stat(3, 2)), 3);
        assert_eq!(ratio_blocks(stat(u32::MAX, u32::MAX)), 3);
    }

    #[test]
    fn change_spans_falls_back_as_room_shrinks() {
        let theme = Theme::default();
        let text = |c, room| -> String {
            change_spans(c, room, &theme)
                .iter()
                .map(|s| s.content.as_ref())
                .collect()
        };
        let c = Some(stat(12, 3));
        assert_eq!(text(c, 13), " +12 −3 ▰▰▰▰▰");
        assert_eq!(text(c, 12), " +12 −3");
        assert_eq!(text(c, 7), " +12 −3");
        assert_eq!(text(c, 6), "");
        assert_eq!(text(None, 80), "");
        assert_eq!(text(Some(stat(0, 0)), 80), "");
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

    fn toast_app(texts: &[&str]) -> App {
        let mut app = worktree_app(AgentState::Idle, 1);
        for text in texts {
            app.toasts.push(Toast {
                text: (*text).into(),
                kind: ToastKind::Info,
                pane: None,
                born: Instant::now(),
            });
        }
        app
    }

    #[test]
    fn toast_draws_top_right() {
        let app = toast_app(&["saved"]);
        let main = layout(Rect::new(0, 0, 100, 20), app.sidebar_cols(), app.show_bar()).main;
        assert_eq!(toast_areas(&app, main), [(0, Rect::new(91, main.y, 9, 3))]);
        let shown = screen(&app, 100, 20);
        let lines: Vec<&str> = shown.lines().collect();
        assert!(lines[0].ends_with("╭───────╮"), "{shown}");
        assert!(lines[1].ends_with("│› saved│"), "{shown}");
        assert!(lines[2].ends_with("╰───────╯"), "{shown}");
    }

    #[test]
    fn toasts_stack_newest_first() {
        let app = toast_app(&["older", "newer"]);
        let shown = screen(&app, 100, 20);
        let lines: Vec<&str> = shown.lines().collect();
        assert!(lines[1].contains("› newer"), "{shown}");
        assert!(lines[4].contains("› older"), "{shown}");
        // No room for the second.
        assert_eq!(toast_areas(&app, Rect::new(0, 0, 100, 5)).len(), 1);
    }

    #[test]
    fn long_toast_is_truncated() {
        let text = "修正".repeat(60);
        let app = toast_app(&[text.as_str()]);
        let main = Rect::new(30, 0, 70, 20);
        assert_eq!(toast_areas(&app, main), [(0, Rect::new(65, 0, 35, 3))]);
        let shown = screen(&app, 100, 20);
        assert!(shown.lines().nth(1).unwrap().contains('…'), "{shown}");
    }

    #[test]
    fn toast_sits_below_the_bar() {
        let mut app = toast_app(&["saved"]);
        app.workspaces.push(octo_protocol::WorkspaceInfo {
            id: octo_protocol::WorkspaceId(2),
            name: "other".into(),
            cwd: None,
            order: 2,
        });
        assert!(app.show_bar());
        let shown = screen(&app, 100, 20);
        let lines: Vec<&str> = shown.lines().collect();
        assert!(!lines[0].contains('╭'), "{shown}");
        assert!(lines[2].ends_with("│› saved│"), "{shown}");
    }

    /// An app with no panes, so the agent list is open.
    fn welcome_app() -> App {
        let mut app = many(0);
        app.profiles = vec!["claude".into(), "codex".into(), "shell".into()];
        app.mode = Mode::Spawn;
        app.spawn = Some(SpawnForm::new(0, false, None, None));
        app
    }

    fn screen(app: &App, width: u16, height: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        (0..height).map(|y| row_text(&term, y) + "\n").collect()
    }

    fn press(app: &mut App, code: KeyCode) {
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    /// Agent 1 working, agent 2 with changes to review, agent 3 idle, with
    /// the board open.
    fn board_app() -> App {
        let mut app = many(3);
        for (i, state) in [AgentState::Working, AgentState::Idle, AgentState::Idle]
            .into_iter()
            .enumerate()
        {
            app.panes[i].info.command = vec!["claude".into()];
            app.panes[i].info.name = format!("agent-{}", i + 1);
            app.panes[i].info.state = state;
        }
        app.panes[1].info.branch = Some("octo/fix".into());
        app.panes[1].info.changes = Some(DiffStat {
            files: 1,
            insertions: 12,
            deletions: 3,
        });
        app.panes[0].column = Some(Column::Working);
        app.panes[1].column = Some(Column::Review);
        app.panes[2].column = None;
        app.mode = Mode::Board { selected: None };
        app
    }

    #[test]
    fn board_draws_columns_cards_and_footer() {
        let shown = screen(&board_app(), 130, 20);
        let lines: Vec<&str> = shown.lines().collect();
        for heading in [
            "Working 1",
            "Needs you 0",
            "Ready to review 1",
            "PR open 0",
            "Merged 0",
        ] {
            assert!(lines[0].contains(heading), "{shown}");
        }
        assert!(lines[1].contains("agent-1"), "{shown}");
        assert!(lines[1].contains("agent-2"), "{shown}");
        assert!(lines[3].contains("octo/fix +12 −3"), "{shown}");
        assert!(lines[18].contains("1 idle"), "{shown}");
        assert!(!shown.contains("agent-3"), "{shown}");
    }

    #[test]
    fn board_says_how_many_cards_are_cut() {
        let mut app = many(4);
        for p in &mut app.panes {
            p.column = Some(Column::Merged);
        }
        app.mode = Mode::Board { selected: None };
        let shown = screen(&app, 120, 12);
        assert!(shown.contains("Merged 4"), "{shown}");
        assert!(shown.contains("+2 more"), "{shown}");
    }

    #[test]
    fn board_is_a_list_on_a_narrow_screen() {
        let shown = screen(&board_app(), 80, 20);
        let lines: Vec<&str> = shown.lines().collect();
        assert!(lines[0].contains("Working 1"), "{shown}");
        assert!(lines[1].contains("agent-1"), "{shown}");
        assert!(lines[2].contains("Ready to review 1"), "{shown}");
        assert!(lines[3].contains("agent-2"), "{shown}");
        assert!(lines[18].contains("1 idle"), "{shown}");
        assert!(!shown.contains("Needs you"), "{shown}");
    }

    #[test]
    fn board_list_keeps_the_selection_visible() {
        let mut app = many(9);
        for p in &mut app.panes {
            p.column = Some(Column::Merged);
        }
        app.mode = Mode::Board {
            selected: Some(PaneId(9)),
        };
        let shown = screen(&app, 80, 7);
        assert!(shown.contains("agent-9"), "{shown}");
        assert!(!shown.contains("agent-1"), "{shown}");
    }

    #[test]
    fn board_says_when_it_has_no_cards() {
        let mut app = many(1);
        app.panes[0].info.command = vec!["claude".into()];
        app.panes[0].column = None;
        app.mode = Mode::Board { selected: None };
        for width in [80, 130] {
            let shown = screen(&app, width, 20);
            assert!(shown.contains("No agents on the board"), "{shown}");
            assert!(shown.contains("1 idle"), "{shown}");
        }
    }

    #[test]
    fn board_clicks_hit_the_cards_drawn() {
        let app = board_app();
        let card = |id| Some(Target::BoardCard(PaneId(id)));
        let wide = Rect::new(0, 0, 130, 20);
        assert_eq!(hit(&app, wide, 3, 2), card(1));
        assert_eq!(hit(&app, wide, 55, 4), card(2));
        assert_eq!(hit(&app, wide, 30, 2), Some(Target::BoardOutside));
        assert_eq!(hit(&app, wide, 3, 19), None, "the status line");
        let narrow = Rect::new(0, 0, 80, 20);
        assert_eq!(hit(&app, narrow, 3, 1), card(1));
        assert_eq!(hit(&app, narrow, 3, 3), card(2));
        assert_eq!(hit(&app, narrow, 3, 0), Some(Target::BoardOutside));
    }

    #[test]
    fn help_screen_lists_keys_and_versions() {
        let mut app = many(1);
        app.server_version = "0.0.1".into();
        app.mode = Mode::Help { scroll: 0 };
        let shown = screen(&app, 100, 60);
        assert!(shown.contains("View & session"), "{shown}");
        assert!(shown.contains("Ctrl-B ? "), "{shown}");
        assert!(shown.contains("Mouse"), "{shown}");
        let footer = format!("octo {} · theme ", env!("CARGO_PKG_VERSION"));
        assert!(shown.contains(&footer), "{shown}");
        assert!(shown.contains("· server "), "{shown}");
    }

    #[test]
    fn help_screen_closes_on_an_outside_click() {
        let mut app = many(1);
        app.mode = Mode::Help { scroll: 0 };
        let screen = Rect::new(0, 0, 120, 60);
        assert_eq!(hit(&app, screen, 0, 0), Some(Target::HelpOutside));
        assert_eq!(hit(&app, screen, 60, 30), None);
    }

    #[test]
    fn help_screen_scrolls_on_a_small_terminal() {
        let mut app = many(1);
        app.mode = Mode::Help { scroll: 0 };
        let area = Rect::new(0, 0, 40, 12);
        app.help_bounds = help_bounds(&app, area);
        let top = screen(&app, 40, 12);
        assert!(top.contains("Agents"), "{top}");
        press(&mut app, KeyCode::Char('G'));
        let bottom = screen(&app, 40, 12);
        assert!(bottom.contains("wheel"), "{bottom}");
        assert!(!bottom.contains("Agents"), "{bottom}");
    }

    /// A row of the logo that never moves.
    const EYES: &str = r"/  o     o  \";

    #[test]
    fn welcome_logo_waves_its_tentacles() {
        let mut app = welcome_app();
        let rest = screen(&app, 80, 24);
        app.frame = 4;
        let waved = screen(&app, 80, 24);
        let top = rest.lines().position(|l| l.contains(".-----.")).unwrap();
        for (row, (a, b)) in rest.lines().zip(waved.lines()).enumerate() {
            let tentacles = (top + 5..top + 8).contains(&row);
            assert_eq!(a != b, tentacles, "row {row}:\n{rest}\n{waved}");
        }
    }

    /// [`welcome_app`] in a repository, with everything answered.
    fn welcome_launch_app(github: GithubStatus) -> App {
        let mut app = welcome_app();
        app.home = Some("/home/u".into());
        app.launch = Some(Launch {
            cwd: "/home/u/code/octo".into(),
            repo: Some(RepoInfo {
                repo: true,
                branch: Some("master".into()),
                changed: 3,
                ..RepoInfo::default()
            }),
            github: Some(github),
        });
        app
    }

    #[test]
    fn welcome_says_where_you_are() {
        let app = welcome_launch_app(GithubStatus::OpenIssues(4));
        // The sidebar leaves 50 of 80 columns: too few for the issues.
        assert!(screen(&app, 80, 24).contains("master · 3 changed"));
        let text = screen(&app, 100, 24);
        for part in [
            EYES,
            TAGLINE,
            "~/code/octo · ⎇ master · 3 changed · 4 issues (Ctrl-B I)",
            "start an agent",
            "task      ▏",
            "worktree  [ ] off",
        ] {
            assert!(text.contains(part), "missing {part} in\n{text}");
        }
    }

    #[test]
    fn welcome_info_row_narrows_from_the_end() {
        let app = welcome_launch_app(GithubStatus::OpenIssues(100));
        let row = |width| launch_line(&app, width).unwrap().to_string();
        assert!(row(80).ends_with("100+ issues (Ctrl-B I)"));
        assert_eq!(row(40), "~/code/octo · ⎇ master · 3 changed");
        assert_eq!(row(30), "~/code/octo · ⎇ master");
        assert_eq!(row(18), "…e/octo · ⎇ master");
        for width in 0..20 {
            assert!(self::width(&row(width)) <= width, "{width}");
        }
    }

    #[test]
    fn welcome_omits_what_is_zero() {
        let mut app = welcome_launch_app(GithubStatus::OpenIssues(0));
        app.launch.as_mut().unwrap().repo.as_mut().unwrap().changed = 0;
        let row = launch_line(&app, 80).unwrap().to_string();
        assert_eq!(row, "~/code/octo · ⎇ master");
    }

    #[test]
    fn welcome_reports_the_first_problem() {
        let mut app = welcome_launch_app(GithubStatus::NotLoggedIn);
        let problem = |app: &App| launch_problem(app).map(|l| l.to_string());
        let gh = "gh is not logged in: run gh auth login";
        assert!(screen(&app, 80, 24).contains(gh));

        let repo = |app: &mut App, change: fn(&mut RepoInfo)| {
            change(app.launch.as_mut().unwrap().repo.as_mut().unwrap());
        };
        repo(&mut app, |r| r.missing_profiles = vec!["codex".into()]);
        assert_eq!(problem(&app).as_deref(), Some(gh), "claude is chosen");
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Right);
        let codex = "the command for codex is not installed";
        assert_eq!(problem(&app).as_deref(), Some(codex));
        repo(&mut app, |r| r.git_missing = true);
        assert_eq!(problem(&app).as_deref(), Some("git is not installed"));

        app.launch.as_mut().unwrap().repo = None;
        app.launch.as_mut().unwrap().github = Some(GithubStatus::Unavailable);
        assert_eq!(problem(&app), None);
    }

    #[test]
    fn welcome_rows_never_take_from_the_form() {
        let app = welcome_launch_app(GithubStatus::NotLoggedIn);
        let mut bare = welcome_app();
        bare.home = app.home.clone();
        let fields = |text: &str| {
            ["start an agent", "task ", "folder", "worktree"].map(|part| text.contains(part))
        };
        for h in 1..26 {
            let with = screen(&app, 80, h);
            assert_eq!(fields(&with), fields(&screen(&bare, 80, h)), "{h}:\n{with}");
        }
        // The problem outlasts the info row, which outlasts the tagline.
        let text = screen(&app, 80, 12);
        assert!(text.contains("gh is not logged in"), "{text}");
        assert!(
            !text.contains("master") && !text.contains(TAGLINE),
            "{text}"
        );
    }

    #[test]
    fn welcome_lists_agents() {
        let mut app = welcome_app();
        let text = screen(&app, 80, 24);
        for part in [
            EYES,
            TAGLINE,
            "start an agent",
            "task      ▏",
            " claude  codex  shell ",
            "worktree  [ ] off",
            "esc cancel",
        ] {
            assert!(text.contains(part), "missing {part} in\n{text}");
        }
        assert!(!text.contains('╭'), "no popup:\n{text}");
        press(&mut app, KeyCode::BackTab);
        press(&mut app, KeyCode::Char(' '));
        assert!(screen(&app, 80, 24).contains("[x] on"));
        press(&mut app, KeyCode::Esc);
        let text = screen(&app, 80, 24);
        assert!(text.contains("press enter to start an agent"));
        assert!(text.contains("c new agent"));
        assert!(!text.contains("worktree"));
        app.profiles.clear();
        assert!(screen(&app, 80, 24).contains("no agent profiles"));
    }

    #[test]
    fn welcome_drops_the_logo_when_short() {
        let app = welcome_app();
        // One status row, so `main` is one shorter than the screen.
        let text = screen(&app, 80, 14);
        assert!(!text.contains(EYES), "{text}");
        assert!(text.contains(TAGLINE));
        assert!(text.contains("task") && text.contains("worktree"));
        let text = screen(&app, 80, 11);
        assert!(!text.contains(TAGLINE), "{text}");
        assert!(text.contains("start an agent") && text.contains("worktree"));
    }

    #[test]
    fn welcome_fits_a_tiny_screen() {
        let mut app = welcome_app();
        for w in [1, 5, 12, 40] {
            for h in 1..16 {
                screen(&app, w, h);
            }
        }
        // The focused field stays in view.
        assert!(screen(&app, 40, 2).contains("task      ▏"));
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Right);
        assert!(screen(&app, 40, 2).contains(" shell "));
    }

    #[test]
    fn welcome_shows_in_an_empty_workspace() {
        let mut app = many(1);
        app.profiles = vec!["claude".into()];
        app.on_server(ServerMsg::WorkspaceAdded(octo_protocol::WorkspaceInfo {
            id: WorkspaceId(2),
            name: "two".into(),
            cwd: None,
            order: 2,
        }));
        assert!(!screen(&app, 110, 20).contains(TAGLINE));
        app.switch_workspace(WorkspaceId(2));
        assert!(screen(&app, 110, 20).contains(TAGLINE));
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

    #[test]
    fn draws_the_spawn_dialog_for_issues() {
        let mut app = two_agent_app();
        app.spawn = Some(SpawnForm::for_issues(0, None, vec![142, 150]));
        app.mode = Mode::Spawn;
        let text = screen(&app, 100, 24);
        for part in [" Start from #142, #150 ", "note (optional)", "[x] required"] {
            assert!(text.contains(part), "missing {part} in\n{text}");
        }
        assert!(!text.contains("name "), "{text}");
    }

    #[test]
    fn a_pane_shows_its_issue_until_it_has_a_pull_request() {
        let mut app = two_agent_app();
        app.panes[0].info.issue = Some(142);
        let text = screen(&app, 120, 24);
        assert!(text.contains("#142"), "{text}");
    }

    #[test]
    fn draws_the_spawn_dialog() {
        let mut app = two_agent_app();
        app.profiles = vec!["claude".into(), "codex".into()];
        command(&mut app, 'c');
        let text = screen(&app, 100, 24);
        for part in [
            " new agent ",
            "task      ▏",
            " claude  codex ",
            "name      claude",
            "[ ] off",
            "^N start another",
        ] {
            assert!(text.contains(part), "missing {part} in\n{text}");
        }

        app.home = Some("/home/u".into());
        let spawn = app.spawn.as_mut().unwrap();
        spawn.default_folder = Some("/home/u/code".into());
        assert!(screen(&app, 100, 24).contains("folder    ~/code"));
        let spawn = app.spawn.as_mut().unwrap();
        spawn.folder = Some(format!("/srv/{}/end", "x".repeat(80)));
        spawn.field = Field::Folder;
        let text = screen(&app, 100, 24);
        assert!(
            text.contains("xxx/end▏") && !text.contains("/srv"),
            "{text}"
        );
        assert!(screen(&app, 100, 4).contains("xxx/end▏"));
        let spawn = app.spawn.as_mut().unwrap();
        spawn.clear_field();
        assert!(screen(&app, 100, 24).contains("folder    ▏~/code"));
        let spawn = app.spawn.as_mut().unwrap();
        (spawn.folder, spawn.field) = (None, Field::Task);

        app.on_paste("fix the login bug\nand add a test".into());
        let text = screen(&app, 100, 24);
        assert!(text.contains("and add a test▏"), "{text}");
        assert!(text.contains("name      fix-login-bug-add"), "{text}");

        // Only the last rows of a long task show.
        app.on_paste("\n3\n4\n5\n6\n7\nlast".into());
        let text = screen(&app, 100, 24);
        assert!(!text.contains("fix the login"), "{text}");
        assert!(text.contains("last▏") && text.contains("[ ] off"), "{text}");

        // Short: the focused field stays, the others go.
        let text = screen(&app, 100, 6);
        assert!(text.contains("last▏"), "{text}");
        assert!(!text.contains("worktree"), "{text}");
        press(&mut app, KeyCode::BackTab);
        let text = screen(&app, 100, 4);
        assert!(text.contains("worktree  [ ] off"), "{text}");
        for width in [1, 8, 12, 30] {
            for height in 1..12 {
                screen(&app, width, height);
            }
        }

        // The chosen agent is scrolled into view.
        app.profiles = (0..12).map(|i| format!("agent-{i}")).collect();
        app.spawn.as_mut().unwrap().profile = 11;
        assert!(screen(&app, 100, 24).contains("agent-11"));
    }

    #[test]
    fn draws_the_spawn_dialog_for_a_split() {
        let mut app = two_agent_app();
        app.open_split_pick(Dir::Down);
        press(&mut app, KeyCode::Char('2'));
        let text = screen(&app, 100, 24);
        assert!(text.contains("new agent · split down"), "{text}");
    }

    #[test]
    fn draws_the_split_picker() {
        let mut app = two_agent_app();
        app.open_split_pick(Dir::Right);
        let text = render(&app);
        assert!(text.contains("split right"));
        assert!(text.contains("new claude"));
    }

    #[test]
    fn split_draws_a_divider_and_marks_the_visible_agent() {
        let mut app = two_agent_app();
        assert!(divider_areas(&app, Rect::new(0, 0, 90, 8)).is_empty());
        assert!(!render(&app).contains('▎'));
        app.open_split_pick(Dir::Right);
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(divider_areas(&app, Rect::new(0, 0, 90, 8)).len(), 1);
        let text = render(&app);
        // The sidebar's border is a `│` too, so look for the focus mark.
        assert!(text.contains('▐'));
        assert!(text.contains('▎'));
    }

    /// The divider cells of `app` drawn on a 110x11 screen, top to bottom.
    fn divider_column(app: &App) -> Vec<(String, Color)> {
        let mut term = Terminal::new(TestBackend::new(110, 11)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        let main = layout(term.backend().buffer().area, Some(SIDEBAR_WIDTH), false).main;
        let d = divider_areas(app, main)[0].rect;
        d.rows()
            .map(|r| {
                let cell = &term.backend().buffer()[(r.x, r.y)];
                (cell.symbol().to_owned(), cell.fg)
            })
            .collect()
    }

    #[test]
    fn divider_marks_the_side_of_the_focused_tile() {
        let mut app = many(2);
        app.splits
            .as_mut()
            .unwrap()
            .split(PaneId(1), Dir::Right, PaneId(2));
        let accent = app.theme().accent;
        let all = |app: &App, symbol: &str| {
            divider_column(app)
                .iter()
                .all(|(s, fg)| s == symbol && *fg == accent)
        };
        assert!(all(&app, "▌"));
        app.show(PaneId(2));
        assert!(all(&app, "▐"));
    }

    #[test]
    fn divider_marks_only_the_rows_of_a_stacked_focused_tile() {
        let mut app = many(3);
        let tree = app.splits.as_mut().unwrap();
        tree.split(PaneId(1), Dir::Right, PaneId(2));
        tree.split(PaneId(2), Dir::Down, PaneId(3));
        app.show(PaneId(3));
        let plain = ("│".to_owned(), app.theme().border);
        let marked = ("▐".to_owned(), app.theme().accent);
        let column = divider_column(&app);
        let first = column.iter().position(|c| *c == marked).unwrap();
        assert!(first > 0);
        assert!(column[..first].iter().all(|c| *c == plain));
        assert!(column[first..].iter().all(|c| *c == marked));
    }

    #[test]
    fn prefix_hints_include_split_keys() {
        let mut app = two_agent_app();
        app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        let text = render(&app);
        assert!(text.contains("split right"));
        assert!(text.contains("unsplit"));
    }

    /// Sends a left button event at `column` on a screen of `width` columns,
    /// with what is under it.
    fn point(
        app: &mut App,
        width: u16,
        kind: fn(MouseButton) -> MouseEventKind,
        column: u16,
    ) -> Vec<Action> {
        let target = hit(app, Rect::new(0, 0, width, 20), column, 5);
        let ev = MouseEvent {
            kind: kind(MouseButton::Left),
            column,
            row: 5,
            modifiers: KeyModifiers::NONE,
        };
        app.on_mouse(ev, target)
    }

    #[test]
    fn sidebar_edge_drag_resizes_and_saves() {
        let mut app = two_agent_app();
        let edge = hit(&app, Rect::new(0, 0, 120, 20), 29, 5);
        assert_eq!(edge, Some(Target::SidebarEdge { max: 80 }));
        point(&mut app, 120, MouseEventKind::Down, 29);
        assert!(point(&mut app, 120, MouseEventKind::Drag, 44).is_empty());
        assert_eq!(app.sidebar_width, 45);
        point(&mut app, 120, MouseEventKind::Drag, 119);
        assert_eq!(app.sidebar_width, 80);
        point(&mut app, 120, MouseEventKind::Drag, 15);
        assert_eq!(app.sidebar_width, SIDEBAR_MIN);
        point(&mut app, 120, MouseEventKind::Drag, 39);
        let actions = point(&mut app, 120, MouseEventKind::Up, 39);
        assert_eq!(actions, vec![Action::SaveSidebarWidth(40)]);
        assert!(app.sidebar_resize.is_none());

        // A lost release saves nothing, and the next press starts over.
        point(&mut app, 120, MouseEventKind::Down, 39);
        point(&mut app, 120, MouseEventKind::Drag, 49);
        assert!(point(&mut app, 120, MouseEventKind::Down, 49).is_empty());
        assert_eq!(app.sidebar_resize.map(|r| r.start), Some(50));
    }

    #[test]
    fn sidebar_edge_snaps_to_the_rail_and_back() {
        let mut app = two_agent_app();
        point(&mut app, 120, MouseEventKind::Down, 29);
        point(&mut app, 120, MouseEventKind::Drag, 44);
        point(&mut app, 120, MouseEventKind::Drag, 12);
        assert!(!app.wide_sidebar);
        assert!(point(&mut app, 120, MouseEventKind::Up, 12).is_empty());
        assert_eq!(app.sidebar_width, SIDEBAR_WIDTH);

        point(&mut app, 120, MouseEventKind::Down, RAIL_WIDTH - 1);
        point(&mut app, 120, MouseEventKind::Drag, 49);
        assert!(app.wide_sidebar);
        let actions = point(&mut app, 120, MouseEventKind::Up, 49);
        assert_eq!(actions, vec![Action::SaveSidebarWidth(50)]);
    }

    #[test]
    fn sidebar_edge_press_alone_saves_nothing() {
        let mut app = two_agent_app();
        // Drawn narrower than it was set: a click keeps the setting.
        app.sidebar_width = 60;
        point(&mut app, 80, MouseEventKind::Down, 39);
        assert!(app.sidebar_resize.is_some());
        assert!(point(&mut app, 80, MouseEventKind::Up, 39).is_empty());
        assert_eq!(app.sidebar_width, 60);

        // A fresh app, so this press is not the second of a double click.
        let mut app = two_agent_app();
        app.wide_sidebar = false;
        point(&mut app, 80, MouseEventKind::Down, RAIL_WIDTH - 1);
        assert!(point(&mut app, 80, MouseEventKind::Up, RAIL_WIDTH - 1).is_empty());
        assert!(!app.wide_sidebar);
    }

    #[test]
    fn sidebar_edge_double_click_resets() {
        let mut app = two_agent_app();
        app.sidebar_width = 45;
        point(&mut app, 120, MouseEventKind::Down, 44);
        point(&mut app, 120, MouseEventKind::Up, 44);
        let actions = point(&mut app, 120, MouseEventKind::Down, 44);
        assert_eq!(actions, vec![Action::SaveSidebarWidth(SIDEBAR_WIDTH)]);
        assert_eq!(app.sidebar_width, SIDEBAR_WIDTH);
        assert!(app.sidebar_resize.is_none());

        // On the rail it opens the sidebar; nothing changed, so no save.
        app.wide_sidebar = false;
        point(&mut app, 120, MouseEventKind::Down, RAIL_WIDTH - 1);
        point(&mut app, 120, MouseEventKind::Up, RAIL_WIDTH - 1);
        assert!(point(&mut app, 120, MouseEventKind::Down, RAIL_WIDTH - 1).is_empty());
        assert!(app.wide_sidebar);
        assert!(app.sidebar_resize.is_none());
    }

    #[test]
    fn sidebar_edge_slow_clicks_do_not_reset() {
        let mut app = two_agent_app();
        app.sidebar_width = 45;
        let first = Instant::now();
        app.press_sidebar_edge(80, first);
        point(&mut app, 120, MouseEventKind::Up, 44);
        app.press_sidebar_edge(80, first + std::time::Duration::from_millis(500));
        assert_eq!(app.sidebar_width, 45);
        assert!(app.sidebar_resize.is_some());

        // A drag in between is not a double click, however quick.
        point(&mut app, 120, MouseEventKind::Drag, 49);
        point(&mut app, 120, MouseEventKind::Up, 49);
        assert!(point(&mut app, 120, MouseEventKind::Down, 49).is_empty());
        assert_eq!(app.sidebar_width, 50);
    }

    #[test]
    fn sidebar_edge_is_accented_while_dragged() {
        let mut app = two_agent_app();
        let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
        let mut color = |app: &App, column: u16| {
            term.draw(|f| draw(f, app)).unwrap();
            term.backend().buffer()[(column, 5)].fg
        };
        for (wide, column) in [(true, 29), (false, RAIL_WIDTH - 1)] {
            app.wide_sidebar = wide;
            assert_eq!(color(&app, column), app.theme().border);
            app.press_sidebar_edge(80, Instant::now());
            assert_eq!(color(&app, column), app.theme().accent);
            // The drag keeps the next press from being a double click.
            point(&mut app, 120, MouseEventKind::Drag, column);
            point(&mut app, 120, MouseEventKind::Up, column);
        }
    }

    #[test]
    fn sidebar_edge_is_inert_when_narrow() {
        let mut app = two_agent_app();
        let edge = hit(&app, Rect::new(0, 0, 69, 20), RAIL_WIDTH - 1, 5);
        assert!(!matches!(edge, Some(Target::SidebarEdge { .. })));
        point(&mut app, 69, MouseEventKind::Down, RAIL_WIDTH - 1);
        assert!(app.sidebar_resize.is_none());
    }

    #[test]
    fn divider_hit_and_drag_resize_the_split() {
        let mut app = two_agent_app();
        app.open_split_pick(Dir::Right);
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let screen = Rect::new(0, 0, 120, 20);
        let main = layout(screen, app.sidebar_cols(), app.show_bar()).main;
        let d = divider_areas(&app, main)[0];
        let ev = |kind, column| ratatui::crossterm::event::MouseEvent {
            kind,
            column,
            row: d.rect.y + 2,
            modifiers: KeyModifiers::NONE,
        };
        use ratatui::crossterm::event::{MouseButton, MouseEventKind};
        let down = ev(MouseEventKind::Down(MouseButton::Left), d.rect.x);
        let target = hit(&app, screen, down.column, down.row);
        assert!(matches!(target, Some(Target::Divider { .. })));
        app.on_mouse(down, target);
        let to = d.area.x + d.area.width * 3 / 4;
        app.on_mouse(ev(MouseEventKind::Drag(MouseButton::Left), to), None);
        let left = app.splits.as_ref().unwrap().areas(main)[0].1.width;
        assert!(left > d.area.width / 2 + 10, "left tile is {left} wide");
        app.on_mouse(ev(MouseEventKind::Up(MouseButton::Left), to), None);
        let after = app.splits.as_ref().unwrap().areas(main)[0].1.width;
        app.on_mouse(
            ev(MouseEventKind::Drag(MouseButton::Left), d.area.x + 5),
            None,
        );
        assert_eq!(app.splits.as_ref().unwrap().areas(main)[0].1.width, after);
    }

    /// An agent with everything a row can show, in a sidebar of `width`.
    fn crowded_app(order: SidebarOrder, width: u16) -> App {
        let mut app = worktree_app(AgentState::Waiting, 1234);
        app.sidebar_order = order;
        app.sidebar_width = width;
        app.panes[0].info.name = "a-rather-long-agent-name".into();
        app.panes[0].info.base = base(12, &[]);
        app.panes[0].info.pr = pull_request(1234);
        app.panes[0].info.overlaps = vec![overlap(2, &["a", "b"])];
        set_todos(&mut app, 3, 5);
        set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit a.rs");
        app.panes[0].info.usage = Some(octo_protocol::TokenUsage {
            context: 124_000,
            window: Some(200_000),
            input: 100_000,
            output: 20_000,
            used_percent: None,
        });
        app
    }

    /// The sidebar's rows, without its edge.
    fn sidebar_text(app: &App) -> Vec<String> {
        let inner = usize::from(app.sidebar_width - 1);
        screen(app, 140, 12)
            .lines()
            .map(|row| {
                row.chars()
                    .take(inner)
                    .collect::<String>()
                    .trim_end()
                    .into()
            })
            .collect()
    }

    #[test]
    fn sidebar_rows_fit_the_narrowest_width() {
        let rows = sidebar_text(&crowded_app(SidebarOrder::Created, SIDEBAR_MIN));
        assert_eq!(rows[1], "▌1 ● ✻ a-rather-lo…");
        assert_eq!(rows[2], "▌    ▰▱▱ 3/5 E… 62%");

        let rows = sidebar_text(&crowded_app(SidebarOrder::Attention, SIDEBAR_MIN));
        assert_eq!(rows[2], "▌● ✻ a-rather-long…");
        assert_eq!(rows[3], "▌  ▰▱▱ 3/5 Edi… 62%");
        // The pull request is the badge that doesn't fit.
        assert_eq!(rows[4], "▌  ↓12 ⚠2 +1234 −3");
    }

    #[test]
    fn sidebar_rows_use_the_widest_width() {
        let badges = "↓12 ⚠2 #1234 +1234 −3";
        let gauge = "━━━╌╌ 62%";
        let rows = sidebar_text(&crowded_app(SidebarOrder::Created, SIDEBAR_MAX));
        let first = format!("▌1 ● ✻ a-rather-long-agent-name {badges}");
        assert_eq!(rows[1], first);
        assert!(rows[2].ends_with(gauge), "{rows:?}");
        assert_eq!(width(&rows[2]), usize::from(SIDEBAR_MAX - 1));

        let rows = sidebar_text(&crowded_app(SidebarOrder::Attention, SIDEBAR_MAX));
        assert_eq!(rows[2], "▌● ✻ a-rather-long-agent-name");
        assert!(rows[3].ends_with(gauge), "{rows:?}");
        assert_eq!(rows[4], format!("▌  {badges}"));
    }

    #[test]
    fn sidebar_shows_change_stats_only_when_they_fit() {
        assert!(render(&worktree_app(AgentState::Idle, 12)).contains("+12 −3"));
        let mut app = worktree_app(AgentState::Waiting, 4_000_000_000);
        app.panes[0].info.title = None;
        app.panes[0].info.name = "claude-with-a-long-name".into();
        // The sidebar's columns only: the tile header has room for the stats.
        let huge: String = screen(&app, 110, 10)
            .lines()
            .map(|row| {
                row.chars()
                    .take(usize::from(SIDEBAR_WIDTH))
                    .collect::<String>()
            })
            .collect();
        assert!(!huge.contains("+4000000000"), "{huge}");
        assert!(huge.contains("claude"), "{huge}");
    }

    fn base(behind: u32, conflicts: &[&str]) -> Option<octo_protocol::BaseStatus> {
        Some(octo_protocol::BaseStatus {
            branch: "main".into(),
            behind,
            conflicts: conflicts.iter().map(|f| (*f).to_owned()).collect(),
        })
    }

    #[test]
    fn sidebar_shows_how_the_base_stands() {
        let mut app = worktree_app(AgentState::Idle, 12);
        app.panes[0].info.base = base(0, &[]);
        assert!(!render(&app).contains('↓'));
        app.panes[0].info.base = base(2, &[]);
        assert!(render(&app).contains("↓2 +12 −3"));
        app.panes[0].info.base = base(2, &["a"]);
        assert!(render(&app).contains("conflict +12 −3"));

        // The stats win over the badge.
        app.panes[0].info.name = "agent-name".into();
        let text = render(&app);
        assert!(!text.contains("conflict"), "{text}");
        assert!(text.contains("+12 −3"), "{text}");
    }

    fn overlap(pane: u32, files: &[&str]) -> octo_protocol::Overlap {
        octo_protocol::Overlap {
            pane: PaneId(pane),
            files: files.iter().map(|f| (*f).to_owned()).collect(),
            total: files.len() as u32,
        }
    }

    #[test]
    fn sidebar_shows_how_many_files_are_shared() {
        let mut app = worktree_app(AgentState::Idle, 12);
        assert!(!render(&app).contains('⚠'));
        app.panes[0].info.base = base(2, &[]);
        app.panes[0].info.overlaps = vec![overlap(2, &["a", "b"]), overlap(3, &["b", "c"])];
        assert!(render(&app).contains("↓2 ⚠3 +12 −3"));

        // The stats and the base win over the count.
        app.panes[0].info.name = "agent-name-".into();
        let text = render(&app);
        assert!(!text.contains('⚠'), "{text}");
        assert!(text.contains("↓2 +12 −3"), "{text}");
    }

    fn pull_request(number: u64) -> Option<octo_protocol::PullRequest> {
        Some(octo_protocol::PullRequest {
            number,
            url: format!("https://github.com/o/r/pull/{number}"),
            branch: "octo/x".into(),
        })
    }

    #[test]
    fn sidebar_shows_the_pr_if_there_is_room() {
        let mut app = worktree_app(AgentState::Idle, 12);
        app.panes[0].info.base = base(2, &[]);
        app.panes[0].info.pr = pull_request(7);
        assert!(render(&app).contains("↓2 #7 +12 −3"));

        app.panes[0].info.name = "agent-name-long".into();
        let text = render(&app);
        assert!(!text.contains("#7"), "{text}");
        assert!(text.contains("+12 −3"), "{text}");
    }

    #[test]
    fn overview_card_shows_the_pr_first() {
        let mut app = worktree_app(AgentState::Idle, 12);
        app.panes[0].info.pr = pull_request(7);
        app.mode = Mode::Overview { selected: 0 };
        let text = screen(&app, 100, 24);
        assert!(text.contains("#7 +12 −3"), "{text}");

        app.panes[0].info.changes = None;
        let text = screen(&app, 100, 24);
        assert!(text.contains(" #7 "), "{text}");
    }

    #[test]
    fn overview_card_names_the_overlap() {
        let mut app = two_agent_app();
        app.panes[0].info.overlaps = vec![overlap(2, &["a.rs", "b.rs", "c.rs"])];
        app.mode = Mode::Overview { selected: 0 };
        let text = screen(&app, 100, 24);
        assert!(text.contains("⚠ shell: a.rs, b.rs +1"), "{text}");

        let mut third = app.panes[1].info.clone();
        third.id = PaneId(3);
        third.name = "codex".into();
        app.on_server(ServerMsg::PaneAdded(third));
        app.panes[0]
            .info
            .overlaps
            .push(overlap(3, &["a.rs", "b.rs", "c.rs", "d.rs"]));
        let text = screen(&app, 200, 24);
        assert!(text.contains("⚠ codex: a.rs, b.rs +2, +1 agent"), "{text}");

        // Peers the app doesn't know are left out.
        app.panes[0].info.overlaps = vec![overlap(9, &["a.rs"])];
        let text = screen(&app, 100, 24);
        assert!(!text.contains("⚠ "), "{text}");
    }

    fn pr_status(state: PrState, checks: PrChecks, changes: bool) -> Option<PrStatus> {
        Some(PrStatus {
            state,
            checks,
            changes_requested: changes,
            approved: false,
        })
    }

    #[test]
    fn pr_status_is_marked_without_relying_on_color() {
        let mut app = worktree_app(AgentState::Idle, 12);
        app.panes[0].info.pr = pull_request(7);
        // Short enough for the longest label to fit beside it.
        app.panes[0].info.name = "cc".into();
        for (status, label) in [
            (None, "#7 "),
            (pr_status(PrState::Open, PrChecks::None, false), "#7 "),
            (pr_status(PrState::Open, PrChecks::Pending, false), "#7…"),
            (pr_status(PrState::Open, PrChecks::Passing, false), "#7✓"),
            (pr_status(PrState::Open, PrChecks::Failing, true), "#7✗"),
            (pr_status(PrState::Open, PrChecks::Passing, true), "#7±"),
            (
                pr_status(PrState::Merged, PrChecks::Passing, false),
                "#7 merged",
            ),
            (
                pr_status(PrState::Closed, PrChecks::Failing, false),
                "#7 closed",
            ),
        ] {
            app.panes[0].info.pr_status = status;
            let side = render(&app);
            assert!(side.contains(label), "{label}: {side}");
            app.mode = Mode::Overview { selected: 0 };
            let card = screen(&app, 100, 24);
            assert!(card.contains(label), "{label}: {card}");
            app.mode = Mode::Normal;
        }
    }

    #[test]
    fn merge_dialog_drops_the_pr_line_once_it_is_merged_or_closed() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.panes[0].info.pr = pull_request(7);
        app.mode = Mode::Confirm(Pending::Discard(PaneId(1)));
        for (state, stays) in [
            (PrState::Open, true),
            (PrState::Merged, false),
            (PrState::Closed, false),
        ] {
            app.panes[0].info.pr_status = pr_status(state, PrChecks::None, false);
            let text = screen(&app, 80, 24);
            assert_eq!(text.contains("stays open"), stays, "{text}");
        }
    }

    #[test]
    fn pr_preview_shows_the_text_and_its_keys() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.pr_preview = Some(PrPreview {
            pane: PaneId(1),
            number: 7,
            text: (1..=40).map(|n| format!("row-{n:02}\n")).collect(),
            scroll: 0,
        });
        app.mode = Mode::PrPreview;
        let text = screen(&app, 80, 24);
        assert!(text.contains("send to agent: PR #7"), "{text}");
        assert!(
            text.contains("row-01") && !text.contains("row-40"),
            "{text}"
        );
        assert!(text.contains("enter send"), "{text}");
        app.pr_preview.as_mut().unwrap().scroll = usize::MAX;
        assert!(screen(&app, 80, 24).contains("row-40"));
    }

    #[test]
    fn catch_up_shows_its_sections_even_on_a_small_screen() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.catch_up = Some(CatchUpView {
            pane: PaneId(1),
            data: CatchUp {
                prompt: Some("fix\x1b[2J it".into()),
                message: Some((1..=40).map(|n| format!("row-{n:02}\n")).collect()),
                ..CatchUp::default()
            },
            scroll: 0,
        });
        app.mode = Mode::CatchUp;
        let text = screen(&app, 80, 24);
        assert!(text.contains("catch me up: "), "{text}");
        assert!(
            text.contains("You asked") && text.contains("fix[2J it"),
            "{text}"
        );
        assert!(!text.contains("row-40"), "{text}");
        assert!(text.contains("esc close"), "{text}");
        app.catch_up.as_mut().unwrap().scroll = usize::MAX;
        let text = screen(&app, 80, 24);
        assert!(
            text.contains("row-40") && text.contains("Needs now"),
            "{text}"
        );
        for (w, h) in [(20, 6), (4, 3), (1, 1)] {
            screen(&app, w, h);
        }
    }

    #[test]
    fn clean_up_dialog_names_the_branch_and_unsent_comments() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.panes[0].info.pr = pull_request(7);
        app.panes[0].info.pr_status = pr_status(PrState::Merged, PrChecks::Passing, false);
        app.drafts.insert(
            PaneId(1),
            vec![Comment {
                path: "a".into(),
                lines: None,
                quote: Vec::new(),
                text: "note".into(),
                rows: (0, 0),
                outdated: false,
            }],
        );
        app.mode = Mode::Confirm(Pending::CleanUpPr(PaneId(1)));
        let text = screen(&app, 80, 24);
        assert!(text.contains("octo/x"), "{text}");
        assert!(text.contains("PR #7 is merged."), "{text}");
        assert!(text.contains("1 unsent comment will be lost"), "{text}");
        assert!(!text.contains("stays open"), "{text}");
    }

    #[test]
    fn merge_dialog_shows_the_pr_stays_open() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.panes[0].info.pr = pull_request(7);
        for pending in [Pending::Merge(PaneId(1)), Pending::Discard(PaneId(1))] {
            app.mode = Mode::Confirm(pending);
            let text = screen(&app, 80, 24);
            assert!(text.contains("PR #7 stays open on GitHub."), "{text}");
        }
    }

    #[test]
    fn confirm_names_the_base_and_the_first_conflicts() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.panes[0].info.base = base(1, &["a.rs", "b.rs", "c.rs", "d.rs", "e.rs"]);
        app.mode = Mode::Confirm(Pending::Update(PaneId(1)));
        let text = screen(&app, 80, 24);
        for part in ["update from main", "y update  esc cancel"] {
            assert!(text.contains(part), "missing {part} in\n{text}");
        }
        app.mode = Mode::Confirm(Pending::Resolve(PaneId(1)));
        let text = screen(&app, 80, 24);
        for part in ["send conflicts to agent", "c.rs", "and 2 more", "y send"] {
            assert!(text.contains(part), "missing {part} in\n{text}");
        }
        assert!(!text.contains("d.rs"), "{text}");
    }

    #[test]
    fn marks_restored_panes() {
        let mut app = worktree_app(AgentState::Idle, 1);
        assert!(!render(&app).contains('↻'));
        app.panes[0].info.restored = true;
        // Once in the sidebar, once in the pane header.
        assert_eq!(render(&app).matches("↻ claude").count(), 2);
    }

    /// Adds or replaces a pane that has just touched `path`.
    fn touch(app: &mut App, id: u32, workspace: u32, path: &str) {
        let mut info = app.panes[0].info.clone();
        info.id = PaneId(id);
        info.workspace = WorkspaceId(workspace);
        info.name = format!("agent{id}");
        info.changed_files = Vec::new();
        info.touched = vec![octo_protocol::FileTouch {
            path: path.into(),
            at: octo_protocol::now_ms() - 7_000,
        }];
        app.on_server(ServerMsg::PaneAdded(info));
    }

    #[test]
    fn draws_the_away_digest() {
        let mut app = worktree_app(AgentState::Idle, 1);
        let pane = app.panes[0].info.id;
        app.away = Some(octo_protocol::AwayDigest {
            since: 1_000,
            away_ms: 20 * 60_000,
            panes: vec![octo_protocol::AwayPane {
                id: pane,
                turns: 3,
                waiting: false,
                exited: false,
                files: vec!["a.rs".into()],
                files_total: 1,
                pr: None,
            }],
        });
        app.mode = Mode::Away { selected: 0 };
        let text = screen(&app, 100, 20);
        assert!(text.contains("While you were away · 20m"), "{text}");
        assert!(text.contains(&app.panes[0].info.name), "{text}");
        assert!(text.contains("3 turns · 1 file: a.rs"), "{text}");
        assert!(text.contains("Enter go · Esc close"), "{text}");
        app.away = None;
        assert!(screen(&app, 100, 20).contains("Nothing new"));
    }

    #[test]
    fn draws_the_file_view() {
        let mut app = worktree_app(AgentState::Idle, 1);
        let mut info = app.panes[0].info.clone();
        info.changed_files = vec!["from_git.rs".into()];
        app.on_server(ServerMsg::PaneUpdated(info));
        touch(&mut app, 2, 1, &format!("{}/leaf.rs", "deep".repeat(40)));
        command(&mut app, 'F');
        let text = render(&app);
        assert!(text.contains("files"));
        assert!(text.contains("from_git.rs"));
        assert!(text.contains("changed"));
        // A long path keeps its end.
        assert!(text.contains("/leaf.rs"));
        assert!(text.contains("agent2"));
        assert!(text.contains("7s"));
        assert!(!text.contains('⚠'));
        let screen = Rect::new(0, 0, 110, 10);
        assert_eq!(hit(&app, screen, 0, 0), Some(Target::FilesOutside));
        assert_eq!(hit(&app, screen, 55, 4), None);
    }

    #[test]
    fn file_view_marks_shared_files() {
        let mut app = worktree_app(AgentState::Idle, 1);
        touch(&mut app, 2, 1, "both.rs");
        touch(&mut app, 3, 1, "both.rs");
        command(&mut app, 'F');
        let text = render(&app);
        assert!(text.contains("⚠ both.rs"));
        assert!(text.contains("agent2"));
        assert!(text.contains("agent3"));
    }

    #[test]
    fn file_view_heads_each_workspace_when_there_are_several() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.workspaces.push(octo_protocol::WorkspaceInfo {
            id: WorkspaceId(2),
            name: "elsewhere".into(),
            cwd: None,
            order: 2,
        });
        touch(&mut app, 2, 1, "one.rs");
        command(&mut app, 'F');
        assert!(!render(&app).contains(" main "));
        touch(&mut app, 3, 2, "two.rs");
        let text = render(&app);
        // The bar names the workspaces too, so look inside the view.
        let view = &text[text.find("╭ files").unwrap()..];
        let at = |s| view.find(s).unwrap();
        assert!(at(" main ") < at("one.rs"));
        assert!(at("one.rs") < at("elsewhere "));
        assert!(at("elsewhere ") < at("two.rs"));
    }

    #[test]
    fn file_view_empty_state() {
        let mut app = worktree_app(AgentState::Idle, 1);
        command(&mut app, 'F');
        assert!(render(&app).contains("No files changed yet"));
    }

    #[test]
    fn draws_the_overview() {
        let mut app = worktree_app(AgentState::Waiting, 1);
        app.on_server(ServerMsg::Output {
            pane: PaneId(1),
            seq: 1,
            data: b"all tests green".to_vec(),
        });
        let mut info = app.panes[0].info.clone();
        info.state_since = octo_protocol::now_ms() - 7_000;
        app.on_server(ServerMsg::PaneUpdated(info));
        command(&mut app, 'o');
        let text = render(&app);
        assert!(text.contains("waiting"));
        assert!(text.contains("all tests green"));
        assert!(text.contains("7s"));
        assert!(text.contains("octo/x"));
        assert!(text.contains("+1 −3"));
    }

    /// The buffer of the overview with `selected` picked.
    fn overview(app: &mut App, selected: usize, width: u16, height: u16) -> Buffer {
        app.mode = Mode::Overview { selected };
        let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        term.backend().buffer().clone()
    }

    #[test]
    fn reply_is_typed_in_the_card() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.panes[0].info.command = vec!["claude".into()];
        app.overview_cols = 1;
        command(&mut app, 'o');
        assert!(screen(&app, 80, 20).contains("r reply"));
        press(&mut app, KeyCode::Char('r'));
        press(&mut app, KeyCode::Char('g'));
        let text = screen(&app, 80, 20);
        let status = text.lines().last().unwrap();
        assert!(text.contains("› g▏"), "{text}");
        assert!(status.contains("enter send  esc cancel"), "{text}");
        assert!(!status.contains('▏'), "{text}");
        press(&mut app, KeyCode::Esc);

        set_activity(&mut app, octo_protocol::ActivityKind::Permission, "run rm");
        press(&mut app, KeyCode::Char('r'));
        let text = screen(&app, 80, 20);
        let keys = "1/2/3 choose  d deny  esc cancel";
        assert_eq!(text.matches(keys).count(), 2, "{text}");
    }

    #[test]
    fn reply_in_the_list_opens_a_dialog() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.panes[0].info.command = vec!["claude".into()];
        command(&mut app, 'o');
        press(&mut app, KeyCode::Char('r'));
        press(&mut app, KeyCode::Char('g'));
        // Too short for a card.
        let text = screen(&app, 80, 7);
        assert!(text.contains("reply to claude"), "{text}");
        assert!(text.contains("g▏"), "{text}");
    }

    #[test]
    fn view_shows_the_queued_prompts() {
        let mut app = worktree_app(AgentState::Working, 1);
        app.panes[0].info.command = vec!["claude".into()];
        app.panes[0].info.queued = vec!["run the tests".into(), "commit".into()];
        // The sidebar and the tile header.
        let text = screen(&app, 100, 24);
        assert!(text.matches("✉ 2").count() >= 2, "{text}");

        app.mode = Mode::Overview { selected: 0 };
        let text = screen(&app, 100, 24);
        assert!(text.contains("✉ 2"), "{text}");

        app.overview_cols = 1;
        let text = screen(&app, 80, 20);
        assert!(text.contains("✉ run the tests"), "{text}");

        press(&mut app, KeyCode::Char('r'));
        let text = screen(&app, 80, 20);
        assert!(text.contains("queue for claude"), "{text}");
        assert!(text.contains("enter queue  esc cancel"), "{text}");
        // Too short for a card.
        let text = screen(&app, 80, 7);
        assert!(text.contains("queue for claude"), "{text}");
    }

    #[test]
    fn agent_is_renamed_in_the_sidebar() {
        let mut app = worktree_app(AgentState::Idle, 1);
        command(&mut app, 'r');
        let text = screen(&app, 80, 20);
        let status = text.lines().last().unwrap();
        assert!(text.contains("1 ○ ✻ claude▏"), "{text}");
        assert!(status.contains("enter save  esc cancel"), "{text}");
        assert!(!text.contains("rename agent"), "{text}");
        // Too narrow for a sidebar.
        let text = screen(&app, 40, 20);
        assert!(text.contains("rename agent"), "{text}");
        assert!(text.contains("claude▏"), "{text}");
    }

    #[test]
    fn workspace_is_renamed_in_the_bar() {
        let mut app = worktree_app(AgentState::Idle, 1);
        // With one workspace there is no bar.
        command(&mut app, ',');
        press(&mut app, KeyCode::Char('x'));
        assert!(screen(&app, 80, 20).contains("rename workspace"));
        press(&mut app, KeyCode::Esc);

        let mut second = app.workspaces[0].clone();
        second.id = octo_protocol::WorkspaceId(2);
        second.order = 2;
        second.name = "other".into();
        app.workspaces.push(second);
        command(&mut app, ',');
        press(&mut app, KeyCode::Char('x'));
        let text = screen(&app, 80, 20);
        assert!(text.lines().next().unwrap().contains("1:x▏"), "{text}");
        assert!(!text.contains("rename workspace"), "{text}");
    }

    #[test]
    fn overview_card_keeps_the_colors_of_the_output() {
        let mut app = worktree_app(AgentState::Working, 1);
        app.on_server(ServerMsg::Output {
            pane: PaneId(1),
            seq: 1,
            data: b"\x1b[32mgreen".to_vec(),
        });
        let buf = overview(&mut app, 0, 80, 10);
        // Inside the card, whose border starts at the corner of the screen.
        assert_eq!(buf[(1, 1)].symbol(), "g");
        assert_eq!(buf[(1, 1)].fg, Color::Indexed(2));
    }

    #[test]
    fn overview_borders_mark_the_selected_and_waiting_cards() {
        let mut app = many(3);
        let mut info = app.panes[1].info.clone();
        info.state = AgentState::Waiting;
        app.on_server(ServerMsg::PaneUpdated(info));
        // The settled borders, once the state change stops glowing.
        for _ in 0..crate::app::PULSE_FRAMES {
            app.tick();
        }
        // Order: the waiting agent-2, then agent-1 and agent-3.
        let buf = overview(&mut app, 1, 80, 20);
        let theme = app.theme();
        let corner = |x: u16, y: u16| (buf[(x, y)].symbol().to_owned(), buf[(x, y)].fg);
        assert_eq!(corner(0, 0), ("┌".into(), theme.waiting));
        assert_eq!(corner(40, 0), ("┏".into(), theme.accent));
        assert_eq!(corner(0, 9), ("┌".into(), theme.border));
    }

    #[test]
    fn overview_keys_follow_the_layout() {
        let mut app = many(3);
        command(&mut app, 'o');
        assert_eq!(overview_cols(&app, Rect::new(0, 0, 80, 20)), 2);
        assert!(screen(&app, 80, 20).contains("←↑↓→"));
        assert_eq!(overview_cols(&app, Rect::new(0, 0, 80, 7)), 0);
        assert!(!screen(&app, 80, 7).contains("←↑↓→"));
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

    #[test]
    fn header_shows_the_todo_count_before_the_activity() {
        let mut app = worktree_app(AgentState::Working, 1);
        set_todos(&mut app, 3, 5);
        set_activity(
            &mut app,
            octo_protocol::ActivityKind::Tool,
            "Edit src/main.rs",
        );
        assert!(render(&app).contains("working · +1 −3 ▰▰▰▰▰ · 3/5 · Edit src/main.rs"));
    }

    #[test]
    fn header_drops_the_todo_count_when_narrow() {
        let mut app = worktree_app(AgentState::Working, 1);
        set_todos(&mut app, 3, 5);
        let mut term = Terminal::new(TestBackend::new(22, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(!row_text(&term, 0).contains('3'), "{}", row_text(&term, 0));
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

    #[test]
    fn header_shows_the_subagent_count_before_the_activity() {
        let mut app = worktree_app(AgentState::Working, 1);
        set_todos(&mut app, 3, 5);
        set_subagents(&mut app, 2);
        set_activity(
            &mut app,
            octo_protocol::ActivityKind::Tool,
            "Edit src/main.rs",
        );
        assert!(render(&app).contains("working · +1 −3 ▰▰▰▰▰ · 3/5 · ⑂2 · Edit src/main.rs"));
    }

    #[test]
    fn overview_card_and_list_show_the_subagent_count() {
        let mut app = worktree_app(AgentState::Working, 1);
        set_subagents(&mut app, 2);
        set_activity(
            &mut app,
            octo_protocol::ActivityKind::Tool,
            "Edit src/main.rs",
        );
        command(&mut app, 'o');
        // Cards, then the list a small screen falls back to.
        for height in [30, 7] {
            let text = screen(&app, 110, height);
            assert!(text.contains("⑂2 Edit src/main.rs"), "{text}");
        }
    }

    #[test]
    fn overview_card_shows_the_todo_progress() {
        let mut app = worktree_app(AgentState::Working, 1);
        set_todos(&mut app, 3, 5);
        set_activity(
            &mut app,
            octo_protocol::ActivityKind::Tool,
            "Edit src/main.rs",
        );
        command(&mut app, 'o');
        let text = screen(&app, 110, 30);
        let rows: Vec<&str> = text.lines().collect();
        let at = rows
            .iter()
            .position(|r| r.contains("▰▰▰▱▱ 3/5 · Writing tests"))
            .expect("progress line on the card");
        assert!(rows[at + 1].contains("Edit src/main.rs"), "{text}");
    }

    #[test]
    fn cards_show_the_context_gauge() {
        let mut app = worktree_app(AgentState::Working, 1);
        app.panes[0].info.usage = Some(octo_protocol::TokenUsage {
            context: 124_000,
            window: Some(200_000),
            input: 100_000,
            output: 20_000,
            used_percent: None,
        });
        let buf = overview(&mut app, 0, 100, 10);
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("+1 −3 ━━━╌╌ 62% "), "{text}");

        app.panes[0].info.changes = None;
        let buf = overview(&mut app, 0, 100, 10);
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains(" ━━━╌╌ 62% "), "{text}");
    }

    #[test]
    fn card_gauge_drops_before_changes() {
        let mut app = worktree_app(AgentState::Working, 12);
        app.panes[0].info.usage = Some(octo_protocol::TokenUsage {
            context: 124_000,
            window: Some(200_000),
            input: 100_000,
            output: 20_000,
            used_percent: None,
        });
        let mut term = Terminal::new(TestBackend::new(13, 5)).unwrap();
        term.draw(|f| draw_card(f, &app, &app.panes[0], false, f.area()))
            .unwrap();
        let buf = term.backend().buffer();
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("+12 −3"), "{text}");
        assert!(!text.contains('%') && !text.contains('╌'), "{text}");
    }

    #[test]
    fn header_shows_activity() {
        let mut app = worktree_app(AgentState::Working, 1);
        assert!(!render(&app).contains("Edit src/main.rs"));
        set_activity(
            &mut app,
            octo_protocol::ActivityKind::Tool,
            "Edit src/main.rs",
        );
        assert!(render(&app).contains("working · +1 −3 ▰▰▰▰▰ · Edit src/main.rs"));
    }

    #[test]
    fn header_keeps_the_branch_when_the_activity_is_long() {
        let mut app = worktree_app(AgentState::Working, 1);
        set_activity(
            &mut app,
            octo_protocol::ActivityKind::Tool,
            &"Edit src/main.rs ".repeat(20),
        );
        let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let row = row_text(&term, 0);
        assert!(row.ends_with("… octo/x "), "{row}");
    }

    #[test]
    fn header_drops_the_place_when_narrow() {
        let mut app = worktree_app(AgentState::Working, 1);
        app.panes[0].info.branch = Some("octo/feature-x".into());
        let header = |cols| {
            let mut term = Terminal::new(TestBackend::new(cols, 10)).unwrap();
            term.draw(|f| draw(f, &app)).unwrap();
            row_text(&term, 0)
        };
        assert!(header(36).ends_with(" …o/feature-x "), "{}", header(36));
        assert!(!header(28).contains("feature"), "{}", header(28));
    }

    #[test]
    fn header_shows_the_changes_after_the_state() {
        let mut app = worktree_app(AgentState::Working, 12);
        set_todos(&mut app, 3, 5);
        set_subagents(&mut app, 2);
        set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit");
        assert!(render(&app).contains("working · +12 −3 ▰▰▰▰▰ · 3/5 · ⑂2 · Edit"));
    }

    #[test]
    fn header_drops_the_bar_before_the_counts_when_narrow() {
        let mut app = worktree_app(AgentState::Working, 12);
        app.panes[0].info.branch = None;
        let header = |cols| {
            let mut term = Terminal::new(TestBackend::new(cols, 10)).unwrap();
            term.draw(|f| draw(f, &app)).unwrap();
            row_text(&term, 0)
        };
        let wide = header(44);
        assert!(wide.contains("working · +12 −3 ▰▰▰▰▰"), "{wide}");
        let narrow = header(32);
        assert!(narrow.contains("working · +12 −3"), "{narrow}");
        assert!(!narrow.contains('▰'), "{narrow}");
        let narrowest = header(24);
        assert!(!narrowest.contains('+'), "{narrowest}");
    }

    #[test]
    fn header_hides_zero_changes() {
        let mut app = worktree_app(AgentState::Working, 0);
        app.panes[0].info.changes = Some(stat(0, 0));
        set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit");
        assert!(render(&app).contains("working · Edit"));
    }

    #[test]
    fn header_cues_the_focused_tile() {
        let mut app = many(2);
        app.splits
            .as_mut()
            .unwrap()
            .split(PaneId(1), crate::split::Dir::Right, PaneId(2));
        let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let tiles = tile_areas(
            &app,
            layout(term.backend().buffer().area, Some(SIDEBAR_WIDTH), false).main,
        );
        let cell = |x: u16| &term.backend().buffer()[(x, 0)];
        let (on, off) = (tiles[0].1.x, tiles[1].1.x);
        assert_eq!(cell(on).symbol(), "▌");
        assert_eq!(cell(on).fg, app.theme().accent);
        assert!(cell(on + 5).modifier.contains(Modifier::BOLD));
        assert_eq!(cell(off).symbol(), " ");
        assert_eq!(cell(off + 5).fg, app.theme().tab);
        assert!(!cell(off + 5).modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn overview_prefers_activity_over_last_line() {
        let mut app = worktree_app(AgentState::Waiting, 1);
        app.on_server(ServerMsg::Output {
            pane: PaneId(1),
            seq: 1,
            data: b"all tests green".to_vec(),
        });
        set_activity(
            &mut app,
            octo_protocol::ActivityKind::Permission,
            "Allow Bash: ls",
        );
        command(&mut app, 'o');
        // Too short for cards. The pane behind the list still shows the output;
        // the overview row must not.
        let text = screen(&app, 110, 7);
        let row = text
            .lines()
            .find(|r| r.contains('│') && r.contains("Allow Bash: ls"))
            .expect("overview row with the activity");
        assert!(!row.contains("all tests green"));
    }

    #[test]
    fn draws_the_diff_view() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.on_server(ServerMsg::Diff {
            pane: PaneId(1),
            text: "@@ -1 +1 @@\n-old\n+\tnew\n".into(),
            truncated: true,
        });
        let text = render(&app);
        assert!(text.contains("⋯"));
        assert!(!text.contains("@@"), "{text}");
        assert!(text.contains("-old"));
        assert!(text.contains("+    new"));
        assert!(text.contains("DIFF (truncated)"));
    }

    #[test]
    fn draws_cursor_range_gutter_and_comments() {
        let mut app = worktree_app(AgentState::Idle, 1);
        command(&mut app, 'v');
        app.on_server(ServerMsg::Diff {
            pane: PaneId(1),
            text: "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1,2 @@\n-old\n+new\n+more\n".into(),
            truncated: false,
        });
        let buffer = |app: &App| {
            let mut term = Terminal::new(TestBackend::new(110, 12)).unwrap();
            term.draw(|f| draw(f, app)).unwrap();
            term
        };
        let find = |term: &Terminal<TestBackend>, what: &str| {
            (0..12u16)
                .find_map(|y| {
                    let row = row_text(term, y);
                    row.find(what).map(|i| (row[..i].chars().count() as u16, y))
                })
                .unwrap_or_else(|| panic!("no {what}"))
        };
        let theme = app.theme();

        let term = buffer(&app);
        for part in ["c comment", "s send", "R refresh"] {
            find(&term, part);
        }
        let cell =
            |term: &Terminal<TestBackend>, at: (u16, u16)| term.backend().buffer()[at].clone();
        let hunk = find(&term, "⋯");
        let drawn: String = (0..12).map(|y| row_text(&term, y)).collect();
        for noise in ["diff --git", "--- a/a", "+++ b/a", "@@"] {
            assert!(!drawn.contains(noise), "{drawn}");
        }
        assert_eq!(cell(&term, find(&term, "-old")).fg, theme.error);
        assert_eq!(cell(&term, find(&term, "+new")).fg, theme.ok);
        let first = find(&term, "▾ a");
        assert_eq!(cell(&term, first).bg, theme.selection);
        assert_ne!(cell(&term, hunk).bg, theme.selection);

        // A comment on the two added lines.
        for code in [KeyCode::Char('G'), KeyCode::Char('k'), KeyCode::Char(' ')] {
            press(&mut app, code);
        }
        press(&mut app, KeyCode::Char('j'));
        let term = buffer(&app);
        for added in ["+new", "+more"] {
            assert_eq!(cell(&term, find(&term, added)).bg, theme.selection);
        }
        for c in "cwhy".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        press(&mut app, KeyCode::Enter);
        let term = buffer(&app);
        for added in ["+new", "+more"] {
            let (x, y) = find(&term, added);
            // Left of the sign: the dot, the number and a space.
            let gutter = cell(&term, (x - 5, y));
            assert_eq!((gutter.symbol(), gutter.fg), ("●", theme.accent));
        }
        let status = row_text(&term, 11);
        assert!(status.contains("DIFF · 1 comment  why"), "{status}");
        assert!(!status.contains("refresh"), "{status}");

        // Once the code is gone the comment sits on the file, as outdated.
        app.on_server(ServerMsg::Diff {
            pane: PaneId(1),
            text: "diff --git a/a b/a\n@@ -1 +1 @@\n-old\n+other\n".into(),
            truncated: false,
        });
        press(&mut app, KeyCode::Char('g'));
        let term = buffer(&app);
        let (x, y) = find(&term, "▾ a");
        assert_eq!(cell(&term, (x - 1, y)).fg, theme.warn);
        assert!(row_text(&term, 11).contains("(outdated) why"));
    }

    #[test]
    fn draws_folded_diff_rows_badge_and_marks() {
        let mut app = worktree_app(AgentState::Idle, 1);
        command(&mut app, 'v');
        app.on_server(ServerMsg::Diff {
            pane: PaneId(1),
            text: "diff --git a/a b/a\n@@ -1 +1,2 @@\n-old\n+new\n+more\n\
                   diff --git a/b b/b\n@@ -1 +1 @@\n-was\n+is\n"
                .into(),
            truncated: false,
        });
        // A comment deep in the first file, which `v` then folds.
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        for code in "cwhy".chars() {
            press(&mut app, KeyCode::Char(code));
        }
        press(&mut app, KeyCode::Enter);
        let render = |app: &App| {
            let mut term = Terminal::new(TestBackend::new(110, 12)).unwrap();
            term.draw(|f| draw(f, app)).unwrap();
            term
        };
        let find = |term: &Terminal<TestBackend>, what: &str| {
            (0..12u16).find_map(|y| {
                let row = row_text(term, y);
                row.find(what).map(|i| (row[..i].chars().count() as u16, y))
            })
        };
        let theme = app.theme();

        let status = row_text(&render(&app), 11);
        assert!(!status.contains("viewed ·"), "{status}");
        press(&mut app, KeyCode::Char('v'));
        let term = render(&app);
        let cell = |at: (u16, u16)| term.backend().buffer()[at].clone();
        let (x, y) = find(&term, "▸ ✓ a  +2 −1").expect("fold row");
        assert_eq!(
            (cell((x - 1, y)).symbol(), cell((x - 1, y)).fg),
            ("●", theme.accent)
        );
        assert_eq!(cell((x, y)).fg, theme.muted);
        assert_eq!(cell(find(&term, "+2 −1").unwrap()).fg, theme.ok);
        assert_eq!(cell(find(&term, "−1").unwrap()).fg, theme.error);
        assert!(find(&term, "+more").is_none());
        // The next file follows, with the cursor on it.
        let next = find(&term, "▾ b  +1 −1").expect("second file");
        assert_eq!(next.1, y + 1);
        assert_eq!(cell(next).bg, theme.selection);
        assert_ne!(cell((x, y)).bg, theme.selection);
        let status = row_text(&term, 11);
        assert!(
            status.contains("DIFF · 1/2 viewed · 1 comment "),
            "{status}"
        );
        for hint in ["[ ] file", "v viewed"] {
            assert!(status.contains(hint), "{status}");
        }

        press(&mut app, KeyCode::Char('k'));
        let term = render(&app);
        let at = find(&term, "▸ ✓ a").expect("fold row");
        assert_eq!(term.backend().buffer()[at].bg, theme.selection);
    }

    /// An app showing a diff that adds one line to each of `paths`.
    fn diff_of_files(paths: &[&str]) -> App {
        let mut app = worktree_app(AgentState::Idle, 1);
        command(&mut app, 'v');
        let text = paths
            .iter()
            .map(|p| format!("diff --git a/{p} b/{p}\n@@ -0,0 +1 @@\n+x\n"))
            .collect();
        app.on_server(ServerMsg::Diff {
            pane: PaneId(1),
            text,
            truncated: false,
        });
        app
    }

    #[test]
    fn diff_panel_groups_files_by_directory() {
        let mut app = diff_of_files(&["README", "src/a.rs", "src/b.rs", "src/ui/c.rs", "z"]);
        let diff = app.diff.as_ref().unwrap();
        let rows: Vec<FileRow> = file_rows(diff, Rect::new(0, 0, 30, 20))
            .into_iter()
            .map(|r| r.0)
            .collect();
        assert_eq!(
            rows,
            [
                FileRow::File(0),
                FileRow::Dir("src".into()),
                FileRow::File(1),
                FileRow::File(2),
                FileRow::Dir("src/ui".into()),
                FileRow::File(3),
                FileRow::File(4),
            ]
        );

        // A comment on the first file, which is then viewed.
        for code in "cwhy".chars() {
            press(&mut app, KeyCode::Char(code));
        }
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('v'));
        let text = screen(&app, 140, 14);
        for part in ["✓ README", "●1 +1 −0", "src/ui/", "   c.rs", "+1 −0│"] {
            assert!(text.contains(part), "missing {part} in\n{text}");
        }
        let mut term = Terminal::new(TestBackend::new(140, 14)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let theme = app.theme();
        let cell = |what: &str| {
            let (x, y) = (0..14u16)
                .find_map(|y| {
                    let row = row_text(&term, y);
                    row.find(what).map(|i| (row[..i].chars().count() as u16, y))
                })
                .unwrap_or_else(|| panic!("no {what}"));
            term.backend().buffer()[(x, y)].clone()
        };
        assert_eq!(cell("✓ README").fg, theme.muted);
        // `v` moved the cursor on to the next file.
        assert_eq!(cell("   a.rs").bg, theme.selection);
        assert_ne!(cell("   b.rs").bg, theme.selection);
    }

    #[test]
    fn diff_panel_marks_shared_files() {
        let mut app = diff_of_files(&["a", "b"]);
        app.panes[0].info.overlaps = vec![overlap(2, &["b"])];
        let text = screen(&app, 140, 14);
        let marked: Vec<&str> = text
            .lines()
            .filter_map(|l| l.split('│').nth(1))
            .filter(|panel| panel.contains('⚠'))
            .collect();
        assert!(
            matches!(marked[..], [row] if row.contains(" b ") && row.contains("⚠ +1 −0")),
            "{text}"
        );
    }

    #[test]
    fn diff_panel_scrolls_to_the_cursors_file() {
        let paths: Vec<String> = (0..20).map(|i| format!("f{i}")).collect();
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let mut app = diff_of_files(&paths);
        let panel = Rect::new(0, 2, 30, 5);
        let shown = |app: &App| {
            let rows = file_rows(app.diff.as_ref().unwrap(), panel);
            assert_eq!(rows.first().map(|r| r.1.y), Some(2));
            rows.into_iter().map(|r| r.0).collect::<Vec<_>>()
        };
        let files = |range: std::ops::Range<usize>| range.map(FileRow::File).collect::<Vec<_>>();
        assert_eq!(shown(&app), files(0..5));
        for _ in 0..7 {
            press(&mut app, KeyCode::Char(']'));
        }
        assert_eq!(shown(&app), files(3..8));
        press(&mut app, KeyCode::Char('G'));
        assert_eq!(shown(&app), files(15..20));
    }

    #[test]
    fn diff_panel_hides_when_narrow_or_of_one_file_and_on_f() {
        let mut app = diff_of_files(&["a", "b"]);
        let diff = app.diff.as_ref().unwrap();
        let areas = |width| diff_areas(&app, diff, Rect::new(10, 1, width, 8));
        assert_eq!(areas(89), (None, Rect::new(10, 1, 89, 8)));
        let (panel, patch) = areas(90);
        assert_eq!(panel, Some(Rect::new(10, 1, 22, 8)));
        assert_eq!(patch, Rect::new(33, 1, 67, 8));
        assert_eq!(areas(60).0, None);
        assert_eq!(areas(200).0.map(|p| p.width), Some(36));

        assert!(screen(&app, 140, 10).contains("+1 −0│"));
        press(&mut app, KeyCode::Char('f'));
        assert!(!screen(&app, 140, 10).contains("+1 −0│"));
        press(&mut app, KeyCode::Char('f'));
        assert!(screen(&app, 140, 10).contains("+1 −0│"));

        let one = diff_of_files(&["a"]);
        let diff = one.diff.as_ref().unwrap();
        assert_eq!(diff_areas(&one, diff, Rect::new(0, 0, 140, 8)).0, None);
    }

    #[test]
    fn diff_panel_hit_finds_files_but_not_directories() {
        let app = diff_of_files(&["src/a.rs", "src/b.rs"]);
        let screen = Rect::new(0, 0, 140, 12);
        let mut term = Terminal::new(TestBackend::new(140, 12)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let find = |what: &str| {
            (0..12u16)
                .find_map(|y| {
                    let row = row_text(&term, y);
                    row.find(what).map(|i| (row[..i].chars().count() as u16, y))
                })
                .unwrap_or_else(|| panic!("no {what}"))
        };
        let at = |(x, y): (u16, u16)| hit(&app, screen, x, y);
        assert_eq!(at(find("   a.rs")), Some(Target::DiffFile(0)));
        assert_eq!(at(find("   b.rs")), Some(Target::DiffFile(1)));
        assert_eq!(at(find("src/ ")), Some(Target::Diff));
        let (divider, y) = find("│ ▾");
        assert_eq!(at((divider, y)), Some(Target::Diff));
        assert_eq!(at((divider + 1, y)), Some(Target::Diff));
    }

    #[test]
    fn draws_the_end_of_a_long_prompt() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.mode = Mode::Prompt(PromptFor::Comment);
        app.input = format!("start {} end", "x".repeat(100));
        let text = screen(&app, 40, 10);
        let status = text.lines().last().unwrap();
        assert!(status.starts_with(" COMMENT  …"), "{status}");
        assert!(status.contains("x end▏"), "{status}");
    }

    #[test]
    fn confirm_asks_before_merging_or_discarding() {
        let mut app = worktree_app(AgentState::Idle, 1);
        command(&mut app, 'm');
        let text = screen(&app, 80, 24);
        for part in [
            "merge branch",
            "octo/x  +1 −3",
            "base branch",
            "y merge  esc cancel",
        ] {
            assert!(text.contains(part), "missing {part} in\n{text}");
        }
        assert!(!text.contains("working."));
        let status = text.lines().last().unwrap();
        assert!(status.contains("y merge  esc cancel"), "{status}");

        let mut app = worktree_app(AgentState::Working, 1);
        command(&mut app, 'X');
        let text = screen(&app, 80, 24);
        for part in [
            "The agent is working.",
            "discard worktree",
            "uncommitted work",
            "y discard",
        ] {
            assert!(text.contains(part), "missing {part} in\n{text}");
        }
    }

    #[test]
    fn confirm_warns_about_unsent_comments() {
        for (key, count, warning) in [
            ('m', 1, "1 unsent comment will be lost"),
            ('X', 2, "2 unsent comments will be lost"),
        ] {
            let mut app = worktree_app(AgentState::Working, 1);
            command(&mut app, 'v');
            app.on_server(ServerMsg::Diff {
                pane: PaneId(1),
                text: "diff --git a/a b/a\n@@ -0,0 +1 @@\n+one\n".into(),
                truncated: false,
            });
            for _ in 0..count {
                // A range always adds a comment instead of editing one.
                for c in " cx".chars() {
                    press(&mut app, KeyCode::Char(c));
                }
                press(&mut app, KeyCode::Enter);
            }
            press(&mut app, KeyCode::Char('q'));
            command(&mut app, key);
            let text = screen(&app, 80, 24);
            for part in [warning, "The agent is working.", "esc cancel"] {
                assert!(text.contains(part), "missing {part} in\n{text}");
            }
        }
    }

    #[test]
    fn confirm_colors_destructive_actions() {
        let app = worktree_app(AgentState::Idle, 1);
        let theme = app.theme();
        let pane = PaneId(1);
        for (pending, color) in [
            (Pending::Merge(pane), theme.accent),
            (Pending::ClosePane(pane), theme.warn),
            (Pending::Discard(pane), theme.error),
            (Pending::CloseWorkspace(WorkspaceId(1)), theme.error),
            (Pending::Quit, theme.error),
        ] {
            let mut app = worktree_app(AgentState::Idle, 1);
            app.mode = Mode::Confirm(pending);
            let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
            term.draw(|f| draw(f, &app)).unwrap();
            let buf = term.backend().buffer();
            let corner = buf.content().iter().find(|c| c.symbol() == "╭");
            assert_eq!(corner.unwrap().fg, color, "{pending:?}");
        }
    }

    #[test]
    fn confirm_fits_a_tiny_screen() {
        let mut app = worktree_app(AgentState::Working, 1);
        app.panes[0].info.branch = Some(format!("octo/{}-end", "long".repeat(30)));
        app.mode = Mode::Confirm(Pending::Discard(PaneId(1)));
        for w in [1, 4, 12, 40] {
            for h in 1..12 {
                screen(&app, w, h);
            }
        }
        assert!(screen(&app, 80, 24).contains("-end  +1 −3"));
        // The keys outlast the text above them.
        assert!(screen(&app, 40, 5).contains("y discard"));
    }

    fn buffer(app: &App) -> Buffer {
        let mut term = Terminal::new(TestBackend::new(110, 24)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        term.backend().buffer().clone()
    }

    #[test]
    fn search_highlights_the_focused_pane_only() {
        let mut app = two_agent_app();
        let id = app.focused().unwrap();
        for pane in [1, 2] {
            app.on_server(ServerMsg::Snapshot {
                pane: PaneId(pane),
                seq: 1,
                size: Size { rows: 3, cols: 10 },
                data: b"zq zq".to_vec(),
            });
        }
        command(&mut app, '[');
        for code in [KeyCode::Char('/'), KeyCode::Char('z'), KeyCode::Char('q')] {
            press(&mut app, code);
        }
        let theme = app.theme();
        let buf = buffer(&app);
        let found: Vec<Color> = buf
            .content()
            .windows(2)
            .filter(|w| w[0].symbol() == "z" && w[1].symbol() == "q")
            .map(|w| w[0].bg)
            .filter(|&bg| bg == theme.accent || bg == theme.selection)
            .collect();
        assert_eq!(app.focused(), Some(id));
        // The older match is plain, the newest is the current one.
        assert_eq!(found, [theme.selection, theme.accent]);
    }

    #[test]
    fn fade_mutes_panes_behind_a_dialog() {
        let mut app = two_agent_app();
        let muted = app.theme().muted;
        let before = buffer(&app);
        command(&mut app, 'q');
        let after = buffer(&app);
        // The sidebar and the pane are left of and above the dialog.
        for y in 0..5 {
            for x in 0..110 {
                let (old, new) = (&before[(x, y)], &after[(x, y)]);
                assert_eq!(new.symbol(), old.symbol(), "({x}, {y})");
                assert_eq!(new.bg, old.bg, "({x}, {y})");
                assert_eq!(new.fg, muted, "({x}, {y})");
                assert!(!new.modifier.contains(Modifier::BOLD), "({x}, {y})");
            }
        }
    }

    #[test]
    fn fade_skips_the_theme_picker_and_status_line() {
        let mut app = two_agent_app();
        let muted = app.theme().muted;
        let before = buffer(&app);
        command(&mut app, 't');
        let after = buffer(&app);
        for x in 0..30 {
            assert_eq!(after[(x, 0)], before[(x, 0)]);
        }

        press(&mut app, KeyCode::Esc);
        command(&mut app, 'q');
        let after = buffer(&app);
        assert!((0..110).any(|x| after[(x, 23)].fg != muted));
    }

    #[test]
    fn prefix_hints_include_review_keys() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        let text = render(&app);
        for hint in ["Review", "v diff", "m merge", "u update", "X discard"] {
            assert!(text.contains(hint), "missing {hint}");
        }
    }

    #[test]
    fn prefix_menu_wraps_on_a_narrow_terminal() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        let mut term = Terminal::new(TestBackend::new(60, 30)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let text: String = (0..30).map(|y| row_text(&term, y)).collect();
        for hint in [
            "Agents",
            "Review",
            "Splits",
            "Workspaces",
            "t theme",
            "q quit",
        ] {
            assert!(text.contains(hint), "missing {hint}");
        }
    }

    #[test]
    fn theme_menu_lists_every_preset_with_its_swatches() {
        let mut app = worktree_app(AgentState::Idle, 1);
        command(&mut app, 't');
        let mut term = Terminal::new(TestBackend::new(110, 12)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let area = theme_area(Rect::new(0, 0, 110, 12));
        for (i, (name, preset)) in Theme::presets().enumerate() {
            let y = area.y + 1 + i as u16;
            let row = row_text(&term, y);
            assert!(row.contains(name), "{name} not in {row}");
            let swatches: Vec<_> = (area.x..area.right())
                .map(|x| term.backend().buffer()[(x, y)].clone())
                .filter(|c| c.symbol() == "●")
                .map(|c| (c.fg, c.bg))
                .collect();
            let colors = [
                preset.accent,
                preset.working,
                preset.waiting,
                preset.ok,
                preset.error,
            ];
            assert_eq!(swatches, colors.map(|c| (c, preset.base)), "{name}");
        }
        assert!(row_text(&term, 11).contains("enter save"));
    }

    #[test]
    fn theme_menu_preview_recolors_the_sidebar() {
        let mut app = worktree_app(AgentState::Waiting, 1);
        command(&mut app, 't');
        for (_, preset) in Theme::presets() {
            let mut term = Terminal::new(TestBackend::new(110, 12)).unwrap();
            term.draw(|f| draw(f, &app)).unwrap();
            let glyph = &term.backend().buffer()[(3, 1)];
            assert_eq!(
                (glyph.fg, glyph.bg),
                (preset.waiting, preset.selection),
                "{preset:?}"
            );
            app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        }
    }

    #[test]
    fn theme_menu_hits_rows_and_outside() {
        let mut app = worktree_app(AgentState::Idle, 1);
        command(&mut app, 't');
        let screen = Rect::new(0, 0, 110, 12);
        let area = theme_area(screen);
        assert_eq!((area.right(), area.bottom()), (110, 11));
        assert_eq!(
            hit(&app, screen, area.x + 2, area.y + 3),
            Some(Target::ThemeRow(2))
        );
        assert_eq!(hit(&app, screen, 0, 0), Some(Target::ThemeOutside));
        assert_eq!(hit(&app, screen, 109, 11), Some(Target::ThemeOutside));
        assert_eq!(hit(&app, screen, area.x, area.y), None);
    }

    #[test]
    fn theme_menu_fits_a_tiny_screen() {
        let mut app = worktree_app(AgentState::Idle, 1);
        command(&mut app, 't');
        for _ in 0..Theme::presets().len() {
            app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        }
        for (w, h) in [(1, 1), (10, 3), (20, 5)] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| draw(f, &app)).unwrap();
            let screen = Rect::new(0, 0, w, h);
            hit(&app, screen, 0, 0);
            assert_eq!(theme_area(screen).intersection(screen), theme_area(screen));
        }
        // Two rows fit, so the list has scrolled to the selected last one.
        let screen = Rect::new(0, 0, 40, 5);
        let last = Theme::presets().len() - 1;
        assert_eq!(hit(&app, screen, 38, 2), Some(Target::ThemeRow(last)));
    }

    #[test]
    fn default_theme_colors() {
        let app = worktree_app(AgentState::Waiting, 1);
        let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let style = |x: u16, y: u16| {
            let cell = &term.backend().buffer()[(x, y)];
            (cell.fg, cell.bg)
        };
        let header_bg = Color::Indexed(240);
        assert_eq!(style(31, 0), (Color::Magenta, header_bg)); // glyph
        let claude = Color::from_u32(0xD97757);
        assert_eq!(style(33, 0), (claude, header_bg)); // icon
        assert_eq!(style(35, 0), (Color::Reset, header_bg)); // name
        let row_bg = Color::Indexed(236);
        assert_eq!(style(1, 1), (Color::DarkGray, row_bg)); // number
        assert_eq!(style(3, 1), (Color::Magenta, row_bg)); // glyph
        assert_eq!(style(5, 1), (claude, row_bg)); // icon
        assert_eq!(style(7, 1), (Color::Reset, row_bg)); // name
        let status_bg = Color::Indexed(234);
        let badge_bg = Color::Indexed(240);
        assert_eq!(style(1, 9), (Color::Reset, badge_bg)); // mode badge
        assert_eq!(style(50, 9), (Color::Reset, status_bg));
        assert_eq!(style(98, 9), (Color::Cyan, status_bg)); // prefix key
    }

    #[test]
    fn sidebar_shows_the_profile_icon() {
        let app = worktree_app(AgentState::Idle, 1);
        let term = drawn(&app);
        assert!(sidebar_line(&term, 1).contains("○ ✻ claude"));
        let cell = term.backend().buffer().content().iter();
        let icon = cell.filter(|c| c.symbol() == "✻").map(|c| c.fg).next();
        assert_eq!(icon, Some(Color::from_u32(0xD97757)));
    }

    #[test]
    fn icons_off_leaves_the_layout_alone() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.icons.style = crate::icons::IconStyle::Off;
        let term = drawn(&app);
        assert!(sidebar_line(&term, 1).contains("○ claude"));
        assert!(!render(&app).contains('✻'));
    }

    #[test]
    fn sidebar_says_no_state_words() {
        for state in [
            AgentState::Idle,
            AgentState::Working,
            AgentState::Waiting,
            AgentState::Exited { code: Some(1) },
        ] {
            let app = worktree_app(state, 1);
            let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
            term.draw(|f| draw(f, &app)).unwrap();
            for y in 1..3 {
                let row: String = row_text(&term, y).chars().take(30).collect();
                assert!(!row.contains(state.label()), "{row}");
            }
            // The ball carries the color.
            let (_, color) = state_glyph(state, app.frame, &app.theme());
            assert_eq!(term.backend().buffer()[(3, 1)].fg, color);
        }
    }

    #[test]
    fn sidebar_colors_stats_and_bars_every_focused_line() {
        let mut app = worktree_app(AgentState::Idle, 12);
        app.panes[0].info.title = Some("fixing".into());
        let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        for y in [1, 2] {
            let cell = &term.backend().buffer()[(0, y)];
            assert_eq!((cell.symbol(), cell.fg), ("▌", app.theme().accent));
        }
        let fg = |symbol: &str| {
            let buf = term.backend().buffer();
            let x = (0..30).find(|&x| buf[(x, 1)].symbol() == symbol);
            buf[(x.expect(symbol), 1)].fg
        };
        assert_eq!(fg("+"), app.theme().ok);
        assert_eq!(fg("−"), app.theme().error);
    }

    #[test]
    fn sidebar_title_counts_agents() {
        assert!(render(&many(2)).contains("2 agents"));
        let mut app = many(2);
        app.sidebar_order = SidebarOrder::Attention;
        let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(row_text(&term, 0).contains(" octo "));
        assert!(!row_text(&term, 0).contains("attention"));
        assert!(!row_text(&term, 0).contains("agents"));
        let heading: String = row_text(&term, 1).chars().take(29).collect();
        assert_eq!(heading, format!(" QUIET {} 2 ", "─".repeat(19)));
    }

    #[test]
    fn sidebar_heading_has_a_rule_when_it_fits() {
        let app = many(1);
        let theme = app.theme();
        let heading = |total| sidebar_heading(&theme, SidebarGroup::NeedsYou, 3, total);

        let line = heading(usize::from(SIDEBAR_MIN) - 1);
        assert_eq!(line.to_string(), " NEEDS YOU ───── 3 ");
        assert_eq!(line.spans[0].style.fg, Some(theme.waiting));
        assert_eq!(line.spans[1].style.fg, Some(theme.border));
        assert_eq!(line.spans[2].style.fg, Some(theme.waiting));
        assert!(!line.spans[1].style.add_modifier.contains(Modifier::BOLD));

        assert_eq!(heading(15).to_string(), " NEEDS YOU ─ 3 ");
        assert_eq!(heading(14).to_string(), " NEEDS YOU  3 ");
    }

    /// The sidebar's columns of row `y`.
    fn sidebar_line(term: &Terminal<TestBackend>, y: u16) -> String {
        row_text(term, y).chars().take(29).collect()
    }

    fn drawn(app: &App) -> Terminal<TestBackend> {
        let mut term = Terminal::new(TestBackend::new(110, 20)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        term
    }

    #[test]
    fn exit_card_lines_cover_code_signal_and_unknown_spawn() {
        let theme = Theme::default();
        let text = |lines: Vec<Line<'static>>| -> Vec<String> {
            lines.iter().map(|l| l.to_string()).collect()
        };
        let mut info = many(1).panes[0].info.clone();
        info.spawned_at = 1_000_000;
        info.state_since = 1_000_000 + 42 * 60_000;
        let now = info.state_since + 3 * 60_000;

        info.state = AgentState::Exited { code: Some(0) };
        assert_eq!(
            text(exit_card_lines(&info, now, "ctrl+b", 80, &theme)),
            [
                "✔ finished",
                "ran 42m · exited 3m ago",
                "r restart · ctrl+b x close"
            ]
        );
        info.state = AgentState::Exited { code: Some(2) };
        assert_eq!(
            exit_card_lines(&info, now, "ctrl+b", 80, &theme)[0].to_string(),
            "✘ exit code 2"
        );
        info.state = AgentState::Exited { code: None };
        assert_eq!(
            exit_card_lines(&info, now, "ctrl+b", 80, &theme)[0].to_string(),
            "✘ killed by signal"
        );
        info.spawned_at = 0;
        let l = text(exit_card_lines(&info, now, "ctrl+b", 80, &theme));
        assert_eq!(l[1], "exited 3m ago");
    }

    #[test]
    fn exit_card_hint_offers_resume_for_claude_and_shortens_when_narrow() {
        let theme = Theme::default();
        let mut info = many(1).panes[0].info.clone();
        info.state = AgentState::Exited { code: Some(0) };
        info.command = vec!["/usr/bin/claude".into()];
        let hint = |info: &PaneInfo, width| {
            let lines = exit_card_lines(info, 0, "ctrl+b", width, &theme);
            lines.last().map(ToString::to_string).unwrap_or_default()
        };
        assert_eq!(hint(&info, 80), "r resume · R fresh · ctrl+b x close");
        assert_eq!(hint(&info, EXIT_CARD_MIN.0), "r resume · R new");
        info.command = vec!["codex".into()];
        assert_eq!(hint(&info, 80), "r restart · ctrl+b x close");
        assert_eq!(hint(&info, EXIT_CARD_MIN.0), "r restart");
    }

    fn exited_app(code: Option<u32>, w: u16, h: u16) -> (App, Terminal<TestBackend>) {
        let mut app = many(1);
        let now = octo_protocol::now_ms();
        let info = &mut app.panes[0].info;
        info.state = AgentState::Exited { code };
        info.spawned_at = now - 45 * 60_000;
        info.state_since = now - 3 * 60_000;
        let (rows, cols) = (h, w);
        let mut data = String::new();
        for i in 0..40 {
            data.push_str(&format!("line {i}\r\n"));
        }
        app.panes[0]
            .mirror
            .reset(octo_protocol::Size { rows, cols }, 1, data.as_bytes());
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        (app, term)
    }

    fn all_text(term: &Terminal<TestBackend>) -> String {
        let h = term.backend().buffer().area.height;
        (0..h)
            .map(|y| row_text(term, y))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn exit_card_shows_for_code_zero_error_and_signal() {
        for (code, want) in [
            (Some(0), "✔ finished"),
            (Some(3), "✘ exit code 3"),
            (None, "✘ killed by signal"),
        ] {
            let (_, term) = exited_app(code, 110, 20);
            let text = all_text(&term);
            assert!(text.contains(want), "{want}: {text}");
            assert!(text.contains("ran 42m"), "{text}");
        }
    }

    #[test]
    fn exit_card_hides_when_scrolled_back() {
        let (mut app, _) = exited_app(Some(0), 110, 20);
        app.panes[0].mirror.scroll_to(5);
        let mut term = Terminal::new(TestBackend::new(110, 20)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(!all_text(&term).contains("finished"));
    }

    #[test]
    fn exit_card_hides_in_a_tiny_tile() {
        let (_, term) = exited_app(Some(0), 110, 20);
        assert!(all_text(&term).contains("finished"));
        let mut app = many(1);
        app.panes[0].info.state = AgentState::Exited { code: Some(0) };
        let mut term = Terminal::new(TestBackend::new(60, 6)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(!all_text(&term).contains("finished"));
    }

    #[test]
    fn grouped_entries_say_more_the_more_they_need_you() {
        let mut app = many(4);
        let waiting = &mut app.panes[1].info;
        waiting.state = AgentState::Waiting;
        waiting.branch = Some("fix".into());
        waiting.base = base(3, &[]);
        waiting.activity = Some(octo_protocol::Activity {
            kind: octo_protocol::ActivityKind::Permission,
            text: "Run cargo publish".into(),
        });
        app.panes[2].info.state = AgentState::Working;
        app.sidebar_order = SidebarOrder::Attention;
        app.tick();
        let term = drawn(&app);
        let line = |y| sidebar_line(&term, y).trim_end().to_owned();
        assert!(line(1).starts_with(" NEEDS YOU"));
        assert_eq!(line(2), " ! $ agent-2");
        assert_eq!(line(3), "   Run cargo publish");
        assert_eq!(line(4), "   ↓3");
        assert_eq!(line(5), "");
        assert!(line(6).starts_with(" WORKING"));
        assert_eq!(line(8), "");
        assert!(line(10).starts_with(" QUIET"));
        assert_eq!(line(11), "▌○ $ agent-1");
        // Quiet, but focused: it keeps its second line.
        assert_eq!(line(12), "▌");
        assert_eq!(line(13), " ○ $ agent-4");
        assert_eq!(line(14), "");
        let buf = term.backend().buffer();
        let theme = app.theme();
        assert_eq!(buf[(1, 1)].fg, theme.waiting);
        assert_eq!(buf[(3, 3)].fg, theme.muted);
        assert_eq!(buf[(5, 13)].fg, theme.muted);
        assert_ne!(buf[(5, 11)].fg, theme.muted);
    }

    #[test]
    fn grouped_entry_keeps_every_focus_bar() {
        let mut app = worktree_app(AgentState::Waiting, 12);
        app.panes[0].info.name = "修正する".repeat(10);
        app.sidebar_order = SidebarOrder::Attention;
        app.tick();
        let term = drawn(&app);
        let buf = term.backend().buffer();
        for y in 2..=4 {
            assert_eq!(buf[(0, y)].symbol(), "▌");
        }
        assert!(sidebar_line(&term, 4).contains("+12 −3"));
    }

    #[test]
    fn grouped_entry_without_a_third_line_puts_badges_by_the_name() {
        let mut app = worktree_app(AgentState::Working, 12);
        app.panes[0].info.base = base(2, &[]);
        app.panes[0].info.pr = pull_request(7);
        app.sidebar_order = SidebarOrder::Attention;
        app.tick();
        assert!(sidebar_line(&drawn(&app), 2).contains("claude ↓2 #7 +12 −3"));

        app.panes[0].info.name = "agent-name-long".into();
        let line = sidebar_line(&drawn(&app), 2);
        assert!(!line.contains("#7"), "{line}");
        assert!(line.contains("+12 −3"), "{line}");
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

    #[test]
    fn typing_to_a_finished_agent_keeps_its_stats() {
        let mut app = worktree_app(AgentState::Waiting, 12);
        app.panes[0].info.usage = usage(62);
        set_todos(&mut app, 3, 5);
        app.sidebar_order = SidebarOrder::Attention;
        app.tick();
        let entry = |app: &App| {
            let term = drawn(app);
            [2, 3, 4].map(|y| sidebar_line(&term, y))
        };
        let waiting = entry(&app);
        assert!(waiting[1].contains("3/5"), "{waiting:?}");
        assert!(waiting[1].contains("62%"), "{waiting:?}");
        assert!(waiting[2].contains("+12 −3"), "{waiting:?}");

        // The first key makes it idle, and it moves to QUIET.
        app.panes[0].info.state = AgentState::Idle;
        app.tick();
        assert_eq!(app.panes[0].group, SidebarGroup::Quiet);
        assert_eq!(entry(&app)[1..], waiting[1..]);
    }

    #[test]
    fn quiet_agent_shows_its_context_on_its_only_line() {
        let mut app = many(2);
        app.panes[1].info.usage = usage(91);
        app.panes[1].info.changes = Some(DiffStat {
            files: 1,
            insertions: 12,
            deletions: 3,
        });
        app.sidebar_order = SidebarOrder::Attention;
        app.tick();
        let line = |app: &App, total| {
            let lines = grouped_entry(app, &app.panes[1], total, 1, false);
            assert_eq!(lines.len(), 1);
            assert_eq!(lines[0].width(), total);
            lines[0].to_string()
        };
        assert_eq!(line(&app, 29), " ○ $ agent-2 +12 −3       91%");
        let entry = grouped_entry(&app, &app.panes[1], 29, 1, false);
        let last = entry[0].spans.last().unwrap();
        assert_eq!(last.style.fg, Some(app.theme().warn));
        // It outlasts the badges, and a long name makes room for it.
        assert_eq!(line(&app, 19), " ○ $ agent-2    91%");
        app.panes[1].info.name = "a-very-long-agent-name".into();
        let long = line(&app, 19);
        assert!(long.ends_with("… 91%"), "{long}");
        // The gauge on the second line already says it.
        let two = grouped_entry(&app, &app.panes[1], 29, 2, false);
        assert!(!two[0].to_string().contains("91%"));
        assert!(two[1].to_string().contains("91%"));
    }

    #[test]
    fn grouped_sidebar_renames_in_place() {
        let mut app = many(1);
        app.sidebar_order = SidebarOrder::Attention;
        app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        app.on_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
        assert_eq!(sidebar_line(&drawn(&app), 2).trim_end(), "▌○ $ agent-1▏");
    }

    /// An app with `n` idle panes named agent-1…
    fn many(n: u32) -> App {
        let panes = (1..=n)
            .map(|i| PaneInfo {
                id: PaneId(i),
                workspace: octo_protocol::WorkspaceId(1),
                name: format!("agent-{i}"),
                profile: "shell".into(),
                command: vec!["sh".into()],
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

    #[test]
    fn bar_hidden_with_one_workspace() {
        let app = many(2);
        assert!(
            layout(
                Rect::new(0, 0, 120, 20),
                Some(SIDEBAR_WIDTH),
                app.show_bar()
            )
            .bar
            .is_none()
        );
        let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(!row_text(&term, 0).contains("main"));
        let app = with_bar();
        assert!(
            layout(
                Rect::new(0, 0, 120, 20),
                Some(SIDEBAR_WIDTH),
                app.show_bar()
            )
            .bar
            .is_some()
        );
    }

    #[test]
    fn bar_shows_waiting_count() {
        let mut app = with_bar();
        let mut waiting = app.panes[0].info.clone();
        waiting.state = AgentState::Waiting;
        waiting.workspace = WorkspaceId(2);
        app.on_server(octo_protocol::ServerMsg::PaneUpdated(waiting));
        let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let row = row_text(&term, 0);
        assert!(row.contains("1:main"), "{row}");
        assert!(row.contains("2:two"), "{row}");
        assert!(row.contains("2:two ●1"), "{row}");
        assert!(!row.contains("1:main ●"), "{row}");
    }

    #[test]
    fn click_bar_switches() {
        let mut app = with_bar();
        let screen = Rect::new(0, 0, 120, 20);
        // " 1:main " is 8 wide, then a gap, then " 2:two ".
        assert_eq!(
            hit(&app, screen, 2, 0),
            Some(Target::Workspace(WorkspaceId(1)))
        );
        assert_eq!(
            hit(&app, screen, 10, 0),
            Some(Target::Workspace(WorkspaceId(2)))
        );
        assert_eq!(hit(&app, screen, 100, 0), None);
        // Below the bar and the sidebar title, entries start on row 2.
        assert_eq!(hit(&app, screen, 3, 1), None);
        assert_eq!(hit(&app, screen, 3, 2), Some(Target::Sidebar(PaneId(1))));
        let target = hit(&app, screen, 10, 0);
        let ev = ratatui::crossterm::event::MouseEvent {
            kind: ratatui::crossterm::event::MouseEventKind::Down(
                ratatui::crossterm::event::MouseButton::Left,
            ),
            column: 10,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        app.on_mouse(ev, target);
        assert_eq!(app.current, WorkspaceId(2));
    }

    #[test]
    fn agent_menu_opens_below_the_pointer_and_fits_the_screen() {
        let mut app = with_bar();
        let screen = Rect::new(0, 0, 120, 20);
        let mut open = |col, row| {
            app.mode = Mode::Menu {
                on: MenuFor::Pane {
                    pane: PaneId(1),
                    col,
                    row,
                },
                selected: 0,
            };
            let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
            term.draw(|f| draw(f, &app)).unwrap();
            (term, hit(&app, screen, col, row + 2))
        };
        let (term, target) = open(5, 2);
        assert!(row_text(&term, 4).contains("Rename"));
        assert!(row_text(&term, 5).contains("Pin"));
        assert!(row_text(&term, 6).contains("Close"));
        assert_eq!(target, None, "the left border");
        // In the corner it moves up and left: rows 15 to 19, the last 10 columns.
        let (term, _) = open(119, 18);
        assert!(row_text(&term, 16).contains("Rename"));
        assert!(row_text(&term, 18).contains("Close"));
        assert_eq!(hit(&app, screen, 112, 16), Some(Target::MenuItem(0)));
        assert_eq!(hit(&app, screen, 112, 18), Some(Target::MenuItem(2)));
    }

    #[test]
    fn workspace_menu_hangs_below_its_entry() {
        let mut app = with_bar();
        let screen = Rect::new(0, 0, 120, 20);
        let target = hit(&app, screen, 2, 0);
        let ev = ratatui::crossterm::event::MouseEvent {
            kind: ratatui::crossterm::event::MouseEventKind::Down(
                ratatui::crossterm::event::MouseButton::Left,
            ),
            column: 2,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        app.on_mouse(ev, target);
        let release = ratatui::crossterm::event::MouseEvent {
            kind: ratatui::crossterm::event::MouseEventKind::Up(
                ratatui::crossterm::event::MouseButton::Left,
            ),
            ..ev
        };
        app.on_mouse(release, target);
        assert!(matches!(app.mode, Mode::Menu { .. }));
        // Border on row 1, entries on rows 2 and 3.
        assert_eq!(hit(&app, screen, 2, 2), Some(Target::MenuItem(0)));
        assert_eq!(hit(&app, screen, 2, 3), Some(Target::MenuItem(1)));
        assert_eq!(hit(&app, screen, 2, 1), None);
        assert_eq!(hit(&app, screen, 60, 10), Some(Target::MenuOutside));
        let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        assert!(row_text(&term, 2).contains("Rename"));
        assert!(row_text(&term, 3).contains("Close"));
    }

    #[test]
    fn hit_finds_sidebar_headers_and_terminals() {
        let mut app = many(2);
        app.splits
            .as_mut()
            .unwrap()
            .split(PaneId(1), crate::split::Dir::Right, PaneId(2));
        let screen = Rect::new(0, 0, 120, 20);
        // Sidebar: 30 wide, title on row 0, entries on rows 1-2 and 4-5.
        assert_eq!(hit(&app, screen, 3, 0), None);
        assert_eq!(hit(&app, screen, 3, 1), Some(Target::Sidebar(PaneId(1))));
        assert_eq!(hit(&app, screen, 3, 2), Some(Target::Sidebar(PaneId(1))));
        assert_eq!(hit(&app, screen, 3, 3), None);
        assert_eq!(hit(&app, screen, 3, 4), Some(Target::Sidebar(PaneId(2))));
        assert_eq!(hit(&app, screen, 3, 6), None);
        // Main is x 30..120: tiles of 45 columns.
        assert_eq!(hit(&app, screen, 31, 0), Some(Target::Header(PaneId(1))));
        assert_eq!(hit(&app, screen, 80, 0), Some(Target::Header(PaneId(2))));
        assert_eq!(
            hit(&app, screen, 80, 4),
            Some(Target::Term {
                pane: PaneId(2),
                col: 5,
                row: 3
            })
        );
        // The status line is nothing.
        assert_eq!(hit(&app, screen, 50, 19), None);
    }

    #[test]
    fn workspace_drag_marks_the_drop_entry() {
        use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

        let left = MouseButton::Left;
        let screen = Rect::new(0, 0, 120, 20);
        let send = |app: &mut App, kind, column| {
            let ev = MouseEvent {
                kind,
                column,
                row: 0,
                modifiers: KeyModifiers::NONE,
            };
            let target = hit(app, screen, column, 0);
            app.on_mouse(ev, target)
        };
        let marks = |app: &App| {
            let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
            term.draw(|f| draw(f, app)).unwrap();
            let buf = term.backend().buffer();
            (0..buf.area.width)
                .filter_map(|x| {
                    let symbol = buf[(x, 0)].symbol();
                    (symbol == "◂" || symbol == "▸").then(|| (symbol.to_owned(), x))
                })
                .collect::<Vec<_>>()
        };
        let mut app = with_bar();
        app.on_server(octo_protocol::ServerMsg::WorkspaceAdded(
            octo_protocol::WorkspaceInfo {
                id: WorkspaceId(3),
                name: "three".into(),
                cwd: None,
                order: 3,
            },
        ));
        let entries = bar_entries(&app, layout(screen, Some(SIDEBAR_WIDTH), true).bar.unwrap());
        let (first, last) = (entries[0].1, entries[2].1);

        for (from, to, mark) in [(first, last, "▸"), (last, first, "◂")] {
            send(&mut app, MouseEventKind::Down(left), from.x);
            assert_eq!(marks(&app), []);
            send(&mut app, MouseEventKind::Drag(left), to.x);
            assert_eq!(marks(&app), [(mark.to_owned(), to.right() - 1)]);
            let actions = send(&mut app, MouseEventKind::Up(left), to.x);
            assert_eq!(actions.len(), 1);
            assert_eq!(marks(&app), []);
        }
    }

    #[test]
    fn sidebar_drag_marks_the_drop_row() {
        use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

        let left = MouseButton::Left;
        let screen = Rect::new(0, 0, 120, 20);
        let send = |app: &mut App, kind, column, row| {
            let ev = MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            };
            let target = hit(app, screen, column, row);
            app.on_mouse(ev, target)
        };
        let marks = |app: &App| {
            let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
            term.draw(|f| draw(f, app)).unwrap();
            let buf = term.backend().buffer();
            let mut found = Vec::new();
            for y in 0..buf.area.height {
                for x in 0..buf.area.width {
                    let symbol = buf[(x, y)].symbol();
                    if symbol == "▲" || symbol == "▼" {
                        found.push((symbol.to_owned(), x, y));
                    }
                }
            }
            found
        };

        for wide in [true, false] {
            let mut app = many(3);
            app.wide_sidebar = wide;
            let areas = layout(screen, app.sidebar_cols(), app.show_bar());
            let area = areas.sidebar.or(areas.rail).unwrap();
            let inner = sidebar_block().inner(area);
            let rows: Vec<u16> = (inner.y..inner.bottom())
                .filter(|&y| hit(&app, screen, inner.x, y).is_some())
                .collect();
            let row_of = |app: &App, id| {
                *rows
                    .iter()
                    .find(|&&y| hit(app, screen, inner.x, y) == Some(Target::Sidebar(PaneId(id))))
                    .unwrap()
            };
            let (first, last) = (row_of(&app, 1), row_of(&app, 3));
            let x = inner.right() - 1;

            for (from, to, mark) in [(first, last, "▼"), (last, first, "▲")] {
                send(&mut app, MouseEventKind::Down(left), inner.x, from);
                assert_eq!(marks(&app), []);
                send(&mut app, MouseEventKind::Drag(left), inner.x, to);
                assert_eq!(marks(&app), [(mark.to_owned(), x, to)]);
                let actions = send(&mut app, MouseEventKind::Up(left), inner.x, to);
                assert_eq!(actions.len(), 1);
                assert_eq!(marks(&app), []);
            }
        }
    }

    #[test]
    fn hit_sidebar_rows_follow_the_three_densities() {
        let app = many(5);
        let row = |id| Some(Target::Sidebar(PaneId(id)));
        // Title, entries, status line. Five two-line entries need 14 rows with
        // gaps and 10 without.
        let gaps = Rect::new(0, 0, 120, 16);
        assert_eq!(hit(&app, gaps, 3, 2), row(1));
        assert_eq!(hit(&app, gaps, 3, 3), None);
        assert_eq!(hit(&app, gaps, 3, 14), row(5));
        let tight = Rect::new(0, 0, 120, 15);
        assert_eq!(hit(&app, tight, 3, 3), row(2));
        assert_eq!(hit(&app, tight, 3, 10), row(5));
        assert_eq!(hit(&app, tight, 3, 11), None);
        let short = Rect::new(0, 0, 120, 11);
        for y in 1..=5 {
            assert_eq!(hit(&app, short, 3, y), row(u32::from(y)));
        }
        assert_eq!(hit(&app, short, 3, 6), None);
    }

    #[test]
    fn sidebar_line_two_shows_activity_over_title() {
        let mut app = worktree_app(AgentState::Working, 1);
        let line = |app: &App| {
            let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
            term.draw(|f| draw(f, app)).unwrap();
            row_text(&term, 2).chars().take(29).collect::<String>()
        };
        assert_eq!(line(&app).trim_start_matches('▌').trim(), "");
        app.panes[0].info.title = Some("fixing".into());
        assert_eq!(line(&app).trim_start_matches('▌').trim(), "fixing");
        set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit a.rs");
        assert_eq!(line(&app).trim_start_matches('▌').trim(), "Edit a.rs");
    }

    #[test]
    fn sidebar_shows_todo_progress_before_the_status() {
        let mut app = worktree_app(AgentState::Working, 1);
        set_todos(&mut app, 3, 5);
        set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit a.rs");
        for order in [SidebarOrder::Created, SidebarOrder::Attention] {
            app.sidebar_order = order;
            let screen = render(&app);
            assert!(screen.contains("▰▱▱ 3/5 Edit a.rs"), "{screen}");
        }
    }

    #[test]
    fn sidebar_line_two_ends_with_usage_and_todos_win() {
        let mut app = worktree_app(AgentState::Working, 1);
        set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit a.rs");
        let text = |app: &App, total: usize| -> String {
            sidebar_line2(app, &app.panes[0].info, Span::raw("▌"), 2, total)
                .spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect()
        };
        assert_eq!(text(&app, 33), "▌  Edit a.rs");
        app.panes[0].info.usage = Some(octo_protocol::TokenUsage {
            context: 124_000,
            window: Some(200_000),
            input: 100_000,
            output: 20_000,
            used_percent: None,
        });
        assert_eq!(text(&app, 33), "▌  Edit a.rs            ━━━╌╌ 62%");
        assert_eq!(text(&app, 22), "▌  Edit a.rs ━━━╌╌ 62%");
        set_todos(&mut app, 3, 5);
        assert_eq!(text(&app, 30), "▌  ▰▱▱ 3/5 Edit a.rs ━━━╌╌ 62%");
        assert_eq!(text(&app, 17), "▌  ▰▱▱ 3/5 E… 62%");
        assert_eq!(text(&app, 12), "▌  ▰▱▱ 3/5 …");
    }

    fn pulsing(theme: Theme) -> App {
        let mut app = worktree_app(AgentState::Working, 1);
        app.saved_theme = theme;
        let mut info = app.panes[0].info.clone();
        info.state = AgentState::Waiting;
        app.on_server(ServerMsg::PaneUpdated(info));
        app
    }

    #[test]
    fn sidebar_row_glows_when_an_agent_starts_waiting() {
        let theme = Theme::parse("octo").unwrap();
        let glow = theme.tint(theme.waiting, 0.35).unwrap();
        let mut app = pulsing(theme);
        for order in [SidebarOrder::Created, SidebarOrder::Attention] {
            app.sidebar_order = order;
            let buf = buffer(&app);
            let lit = buf.content().iter().filter(|c| c.bg == glow).count();
            assert!(lit > 20, "{order:?}: {lit}");
        }
        for _ in 0..crate::app::PULSE_FRAMES {
            app.tick();
        }
        assert!(buffer(&app).content().iter().all(|c| c.bg != glow));
    }

    #[test]
    fn pulse_blinks_the_glyph_in_the_default_theme() {
        let mut app = pulsing(Theme::default());
        let (glyph, _) = state_glyph(AgentState::Waiting, 0, &Theme::default());
        let blinks = |app: &App| {
            let buf = buffer(app);
            buf.content()
                .iter()
                .any(|c| c.symbol() == glyph && c.modifier.contains(Modifier::REVERSED))
        };
        assert!(blinks(&app));
        for _ in 0..3 {
            app.tick();
        }
        assert!(!blinks(&app));
    }

    #[test]
    fn card_border_pulses() {
        let mut app = many(2);
        let mut info = app.panes[1].info.clone();
        info.state = AgentState::Exited { code: Some(1) };
        app.on_server(ServerMsg::PaneUpdated(info));
        let error = app.theme().error;
        let corner = |buf: &Buffer| {
            buf.content()
                .iter()
                .any(|c| c.symbol() == "┏" && c.fg == error)
        };
        assert!(corner(&overview(&mut app, 0, 100, 10)));
        for _ in 0..crate::app::PULSE_FRAMES {
            app.tick();
        }
        assert!(!corner(&overview(&mut app, 0, 100, 10)));
    }

    #[test]
    fn pane_header_pulses() {
        let theme = Theme::parse("octo").unwrap();
        let glow = theme.tint(theme.waiting, 0.35).unwrap();
        let buf = buffer(&pulsing(theme));
        // Past the sidebar, so only the header can be lit.
        let lit = (50..110).filter(|x| (0..24).any(|y| buf[(*x, y)].bg == glow));
        assert_eq!(lit.count(), 60);
    }

    #[test]
    fn sidebar_shows_a_context_gauge() {
        let mut app = worktree_app(AgentState::Working, 1);
        app.panes[0].info.usage = Some(octo_protocol::TokenUsage {
            context: 124_000,
            window: Some(200_000),
            input: 100_000,
            output: 20_000,
            used_percent: None,
        });
        for order in [SidebarOrder::Created, SidebarOrder::Attention] {
            app.sidebar_order = order;
            let screen = render(&app);
            assert!(screen.contains("━━━╌╌ 62%"), "{screen}");
        }
    }

    #[test]
    fn sidebar_hides_a_finished_todo_list() {
        let mut app = worktree_app(AgentState::Working, 1);
        set_todos(&mut app, 5, 5);
        for order in [SidebarOrder::Created, SidebarOrder::Attention] {
            app.sidebar_order = order;
            let term = drawn(&app);
            for y in 0..20 {
                let row = sidebar_line(&term, y);
                assert!(!row.contains("5/5"), "{row}");
            }
        }
    }

    #[test]
    fn sidebar_cuts_the_status_before_the_progress() {
        let mut app = worktree_app(AgentState::Working, 1);
        set_todos(&mut app, 3, 5);
        set_activity(
            &mut app,
            octo_protocol::ActivityKind::Tool,
            &"Edit a very long file name ".repeat(3),
        );
        for order in [SidebarOrder::Created, SidebarOrder::Attention] {
            app.sidebar_order = order;
            let screen = render(&app);
            assert!(screen.contains("▰▱▱ 3/5 Edit"), "{screen}");
            assert!(screen.contains('…'), "{screen}");
        }
    }

    #[test]
    fn sidebar_shows_no_age() {
        let mut app = worktree_app(AgentState::Working, 1);
        app.panes[0].info.state_since = octo_protocol::now_ms() - 3 * 3_600_000;
        set_activity(
            &mut app,
            octo_protocol::ActivityKind::Tool,
            &"修正する".repeat(10),
        );
        let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let buf = term.backend().buffer();
        let row: String = (0..29).map(|x| buf[(x, 2)].symbol()).collect();
        assert!(!row.contains("3h"), "{row}");
        assert!(row.contains('…'), "{row}");
    }

    #[test]
    fn hit_sidebar_rows_follow_attention_order() {
        let mut app = many(3);
        app.panes[2].info.state = octo_protocol::AgentState::Waiting;
        app.sidebar_order = SidebarOrder::Attention;
        app.tick();
        let screen = Rect::new(0, 0, 120, 20);
        assert_eq!(hit(&app, screen, 3, 2), Some(Target::Sidebar(PaneId(3))));
        assert_eq!(hit(&app, screen, 3, 6), Some(Target::Sidebar(PaneId(1))));
        // The focused agent's second line.
        assert_eq!(hit(&app, screen, 3, 7), Some(Target::Sidebar(PaneId(1))));
        assert_eq!(hit(&app, screen, 3, 8), Some(Target::Sidebar(PaneId(2))));
        assert!(render(&app).contains("NEEDS YOU"));
    }

    /// The rail's rows and their `y` in `height` rows.
    fn rail(app: &App, height: u16) -> Vec<(RailRow, u16)> {
        rail_rows(app, Rect::new(0, 0, 4, height))
            .into_iter()
            .map(|(row, r)| (row, r.y))
            .collect()
    }

    #[test]
    fn rail_rows_group_with_blank_rows_first_to_go() {
        use RailRow::{Heading, Pane, Summary};
        use SidebarGroup::{NeedsYou, Quiet, Working};
        let app = grouped();
        let full = |blank: u16| {
            vec![
                (Heading(NeedsYou, 1), 0),
                (Pane(PaneId(2)), 1),
                (Heading(Working, 1), 2 + blank),
                (Pane(PaneId(3)), 3 + blank),
                (Heading(Quiet, 1), 4 + 2 * blank),
                (Pane(PaneId(1)), 5 + 2 * blank),
            ]
        };
        assert_eq!(rail(&app, 8), full(1));
        assert_eq!(rail(&app, 7), full(0));
        assert_eq!(rail(&app, 6), full(0));
        let summary = vec![
            (Summary(NeedsYou, 1), 0),
            (Summary(Working, 1), 1),
            (Summary(Quiet, 1), 2),
        ];
        assert_eq!(rail(&app, 5), summary);
        assert_eq!(rail(&app, 2), summary[..2]);
        assert_eq!(rail(&app, 0), []);
    }

    #[test]
    fn rail_rows_list_in_creation_order_under_a_total() {
        use RailRow::{Pane, Summary, Total};
        use SidebarGroup::{NeedsYou, Quiet, Working};
        let mut app = grouped();
        app.sidebar_order = SidebarOrder::Created;
        assert_eq!(
            rail(&app, 4),
            [
                (Total(3), 0),
                (Pane(PaneId(1)), 1),
                (Pane(PaneId(2)), 2),
                (Pane(PaneId(3)), 3),
            ]
        );
        assert_eq!(
            rail(&app, 3),
            [
                (Summary(NeedsYou, 1), 0),
                (Summary(Working, 1), 1),
                (Summary(Quiet, 1), 2),
            ]
        );
    }

    #[test]
    fn rail_rows_are_empty_without_agents() {
        let mut app = many(0);
        for order in [SidebarOrder::Created, SidebarOrder::Attention] {
            app.sidebar_order = order;
            assert_eq!(rail(&app, 10), []);
        }
    }

    /// The app drawn 50 columns wide, so with the rail.
    fn narrow(app: &App, height: u16) -> Terminal<TestBackend> {
        assert_eq!(app.frame, 0, "the spinner is compared by its first frame");
        let mut term = Terminal::new(TestBackend::new(50, height)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        term
    }

    /// The first `n` rows of the rail under its title row, border included.
    fn rail_text(term: &Terminal<TestBackend>, n: u16) -> Vec<String> {
        (1..=n)
            .map(|y| row_text(term, y).chars().take(5).collect())
            .collect()
    }

    #[test]
    fn rail_draws_the_groups() {
        let mut app = grouped();
        app.frame = 0;
        let term = narrow(&app, 12);
        assert_eq!(
            rail_text(&term, 8),
            [
                " 1  │",
                " ●  │",
                "    │",
                " 1  │",
                " ⠋  │",
                "    │",
                " 1  │",
                "▌○  │",
            ]
        );
    }

    #[test]
    fn rail_shows_why_an_agent_waits() {
        let mut app = grouped();
        app.frame = 0;
        let waiting = |p: &&mut PaneEntry| p.info.state == AgentState::Waiting;
        let p = app.panes.iter_mut().find(waiting).unwrap();
        p.info.activity = Some(octo_protocol::Activity {
            kind: ActivityKind::Permission,
            text: "Run cargo publish".into(),
        });
        assert_eq!(rail_text(&narrow(&app, 12), 2), [" 1  │", " !  │"]);
    }

    #[test]
    fn sidebar_glyph_shows_the_reason() {
        use octo_protocol::PrStatus;
        let app = worktree_app(AgentState::Waiting, 1);
        let theme = app.theme();
        let mut info = app.panes[0].info.clone();
        for (kind, glyph) in [
            (None, "●"),
            (Some(ActivityKind::TurnDone), "●"),
            (Some(ActivityKind::Tool), "●"),
            (Some(ActivityKind::Permission), "!"),
            (Some(ActivityKind::Question), "?"),
        ] {
            info.activity = kind.map(|kind| octo_protocol::Activity {
                kind,
                text: String::new(),
            });
            assert_eq!(sidebar_glyph(&app, &info), (glyph, theme.waiting));
        }

        // The wait comes before the pull request.
        let failing = PrStatus {
            state: PrState::Open,
            checks: PrChecks::Failing,
            changes_requested: false,
            approved: false,
        };
        info.pr_status = Some(failing);
        assert_eq!(sidebar_glyph(&app, &info), ("?", theme.waiting));

        // Once the wait is over, what it was about no longer shows.
        info.state = AgentState::Idle;
        assert_eq!(sidebar_glyph(&app, &info), ("⇡", theme.error));
        info.pr_status = Some(PrStatus {
            checks: PrChecks::Passing,
            changes_requested: true,
            ..failing
        });
        assert_eq!(sidebar_glyph(&app, &info), ("⇡", theme.waiting));
        info.pr_status = None;
        assert_eq!(sidebar_glyph(&app, &info), ("○", theme.idle));
    }

    #[test]
    fn rail_draws_the_flat_list_under_its_total() {
        let mut app = grouped();
        app.sidebar_order = SidebarOrder::Created;
        app.frame = 0;
        let term = narrow(&app, 12);
        assert_eq!(rail_text(&term, 4), [" 3  │", "▌○  │", " ●  │", " ⠋  │"]);
    }

    #[test]
    fn rail_draws_the_focused_mark_and_background() {
        let mut app = grouped();
        app.frame = 0;
        let term = narrow(&app, 12);
        let buf = term.backend().buffer();
        let theme = app.theme();
        assert_eq!(buf[(0, 8)].symbol(), "▌");
        assert_eq!(buf[(0, 8)].fg, theme.accent);
        for x in 0..4 {
            assert_eq!(buf[(x, 8)].bg, theme.selection);
            assert_eq!(buf[(x, 2)].bg, theme.base);
        }
    }

    #[test]
    fn rail_draws_a_summary_when_short() {
        let mut app = grouped();
        app.frame = 0;
        let term = narrow(&app, 7);
        assert_eq!(rail_text(&term, 3), [" ●1 │", " ⠋1 │", " ○1 │"]);
        let theme = app.theme();
        assert_eq!(term.backend().buffer()[(1, 1)].fg, theme.waiting);
        assert_eq!(term.backend().buffer()[(1, 3)].fg, theme.muted);
    }

    #[test]
    fn rail_hit_finds_agents() {
        let app = grouped();
        let screen = Rect::new(0, 0, 50, 12);
        for (y, id) in [(2, 2), (5, 3), (8, 1)] {
            for x in 0..4 {
                assert_eq!(hit(&app, screen, x, y), Some(Target::Sidebar(PaneId(id))));
            }
        }
        // The title row, the counts, a blank row and the border.
        for (x, y) in [(0, 0), (1, 1), (1, 3), (1, 4), (4, 2)] {
            assert_eq!(hit(&app, screen, x, y), None, "{x},{y}");
        }
    }

    #[test]
    fn rail_renames_in_a_dialog() {
        let mut app = many(1);
        command(&mut app, 'r');
        assert!(!screen(&app, 110, 20).contains("rename agent"));
        assert!(screen(&app, 50, 20).contains("rename agent"));
    }

    #[test]
    fn rail_toggles_with_prefix_s() {
        let mut app = many(1);
        let border = |app: &App| {
            let term = drawn(app);
            row_text(&term, 1).chars().position(|c| c == '│')
        };
        assert_eq!(border(&app), Some(29));
        command(&mut app, 's');
        assert_eq!(border(&app), Some(4));
        command(&mut app, 's');
        assert_eq!(border(&app), Some(29));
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

    #[test]
    fn sidebar_shows_the_subagent_tree_when_roomy() {
        for order in [SidebarOrder::Attention, SidebarOrder::Created] {
            let mut app = with_subagents();
            app.sidebar_order = order;
            let text = screen(&app, 110, 24);
            let spin = SPINNER[app.frame % SPINNER.len()];
            assert!(text.contains(&format!("├ {spin} Explore · find")), "{text}");
            assert!(text.contains(&format!("└ {spin} Explore · read")), "{text}");
            let sidebar: String = text
                .lines()
                .map(|l| l.chars().take(29).collect::<String>() + "\n")
                .collect();
            assert!(!sidebar.contains('⑂'), "{sidebar}");
        }
    }

    #[test]
    fn sidebar_shows_a_subagent_badge_when_crowded() {
        let app = with_subagents();
        let inner = Rect::new(0, 0, 29, 10);
        assert!(
            !sidebar_rows(&app, inner)
                .iter()
                .any(|r| matches!(r.0, SidebarRow::Subagents(_)))
        );
        // The title takes one row, the status line another.
        let text = screen(&app, 110, 11);
        assert!(!text.contains("Explore"), "{text}");
        let row = text.lines().find(|l| l.contains("agent-3")).unwrap();
        assert!(row.contains("⑂2"), "{text}");
    }

    #[test]
    fn sidebar_click_on_a_subagent_tree_selects_the_parent() {
        let app = with_subagents();
        let screen = Rect::new(0, 0, 110, 24);
        let inner = sidebar_block().inner(
            layout(screen, app.sidebar_cols(), app.show_bar())
                .sidebar
                .unwrap(),
        );
        let (_, tree) = sidebar_rows(&app, inner)
            .into_iter()
            .find(|r| r.0 == SidebarRow::Subagents(PaneId(3)))
            .expect("a tree row");
        assert_eq!(tree.height, 2);
        for y in tree.y..tree.bottom() {
            assert_eq!(
                hit(&app, screen, tree.x + 2, y),
                Some(Target::Sidebar(PaneId(3)))
            );
        }
    }

    #[test]
    fn pinned_panes_are_listed_under_their_own_heading() {
        use SidebarRow::{Heading, Pane};
        let mut app = grouped();
        // The waiting agent.
        app.panes[1].info.pinned = true;
        let rows = sidebar_rows(&app, Rect::new(0, 0, 29, 20));
        assert_eq!(rows[0].0, Heading(SidebarGroup::Pinned, 1));
        assert_eq!(rows[1].0, Pane(PaneId(2)));
        // As tall as among the agents that need the user.
        assert_eq!(rows[1].1.height, 3);
        assert!(
            !rows
                .iter()
                .any(|(row, _)| matches!(row, Heading(SidebarGroup::NeedsYou, _)))
        );
        assert!(sidebar_line(&drawn(&app), 1).starts_with(" PINNED"));

        let screen = Rect::new(0, 0, 110, 20);
        let inner = sidebar_block().inner(
            layout(screen, app.sidebar_cols(), app.show_bar())
                .sidebar
                .unwrap(),
        );
        let (_, row) = sidebar_rows(&app, inner)[1];
        assert_eq!(
            hit(&app, screen, row.x + 2, row.y),
            Some(Target::Sidebar(PaneId(2)))
        );
    }

    #[test]
    fn pinned_panes_are_flagged_in_the_flat_list() {
        let mut app = many(2);
        app.sidebar_order = SidebarOrder::Created;
        let line = |app: &App| sidebar_entry(app, 1, 2, 29, 1, false)[0].clone();
        let before = line(&app);
        app.panes[1].info.pinned = true;
        let after = line(&app);
        assert_eq!(after.width(), before.width());
        assert!(after.to_string().starts_with(" 2⚑○"), "{after}");

        app.mode = Mode::Prompt(PromptFor::RenamePane(PaneId(2)));
        assert!(line(&app).to_string().starts_with(" 2⚑○"));
    }

    #[test]
    fn pinned_panes_lead_the_rail() {
        let mut app = grouped();
        app.panes[1].info.pinned = true;
        assert_eq!(
            rail(&app, 8)[..2],
            [
                (RailRow::Heading(SidebarGroup::Pinned, 1), 0),
                (RailRow::Pane(PaneId(2)), 1),
            ]
        );
        // Too short for every agent: the counts go by state.
        assert_eq!(
            rail(&app, 3)[0],
            (RailRow::Summary(SidebarGroup::NeedsYou, 1), 0)
        );
    }

    #[test]
    fn grouped_sidebar_takes_the_roomiest_layout_that_fits() {
        use SidebarGroup::{NeedsYou, Quiet, Working};
        use SidebarRow::{Heading, Pane};
        let app = grouped();
        let rows = |height| {
            sidebar_rows(&app, Rect::new(0, 0, 29, height))
                .into_iter()
                .map(|(row, r)| (row, r.y, r.height))
                .collect::<Vec<_>>()
        };
        // `quiet` is the height of the focused quiet agent.
        let full = |blank: u16, quiet: u16| {
            vec![
                (Heading(NeedsYou, 1), 0, 1),
                (Pane(PaneId(2)), 1, 3),
                (Heading(Working, 1), 4 + blank, 1),
                (Pane(PaneId(3)), 5 + blank, 2),
                (Heading(Quiet, 1), 7 + 2 * blank, 1),
                (Pane(PaneId(1)), 8 + 2 * blank, quiet),
            ]
        };
        assert_eq!(rows(12), full(1, 2));
        assert_eq!(rows(11), full(0, 2));
        assert_eq!(rows(10), full(0, 2));
        // It gives up its second line before the others lose theirs.
        assert_eq!(rows(9), full(0, 1));
        let lines = [
            Heading(NeedsYou, 1),
            Pane(PaneId(2)),
            Heading(Working, 1),
            Pane(PaneId(3)),
            Heading(Quiet, 1),
            Pane(PaneId(1)),
        ];
        let one_each = |rows: &[SidebarRow]| {
            rows.iter()
                .zip(0..)
                .map(|(&row, y)| (row, y, 1))
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(8), one_each(&lines));
        assert_eq!(rows(6), one_each(&lines));
        assert_eq!(
            rows(5),
            one_each(&[Pane(PaneId(2)), Pane(PaneId(3)), Pane(PaneId(1))])
        );
        // The focused pane is last in the list.
        assert_eq!(app.focused(), Some(PaneId(1)));
        assert_eq!(rows(2), one_each(&[Pane(PaneId(3)), Pane(PaneId(1))]));
    }

    #[test]
    fn click_on_a_sidebar_heading_does_nothing() {
        let app = grouped();
        let screen = Rect::new(0, 0, 120, 20);
        // The title takes the first row.
        assert_eq!(hit(&app, screen, 3, 1), None);
        assert_eq!(hit(&app, screen, 3, 2), Some(Target::Sidebar(PaneId(2))));
    }

    #[test]
    fn hit_in_overview_finds_cards() {
        let mut app = many(3);
        app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        app.on_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Overview { .. }));
        // Two cards over one, above the status line.
        let screen = Rect::new(0, 0, 80, 20);
        let at = |col, row| hit(&app, screen, col, row);
        assert_eq!(at(0, 0), Some(Target::OverviewRow(0)));
        assert_eq!(at(79, 8), Some(Target::OverviewRow(1)));
        assert_eq!(at(20, 12), Some(Target::OverviewRow(2)));
        assert_eq!(at(60, 12), Some(Target::OverviewOutside));
        assert_eq!(at(0, 19), Some(Target::OverviewOutside));
    }

    #[test]
    fn overview_falls_back_to_the_list_on_a_small_screen() {
        let mut app = many(2);
        command(&mut app, 'o');
        let screen = Rect::new(0, 0, 120, 7);
        assert!(overview_grid(&app, screen).is_none());
        assert!(self::screen(&app, 120, 7).contains(" overview "));
        let area = overview_area(screen, 2);
        assert_eq!(
            hit(&app, screen, area.x + 2, area.y + 2),
            Some(Target::OverviewRow(1))
        );
        assert_eq!(hit(&app, screen, 0, 0), Some(Target::OverviewOutside));
        // The border belongs to the list but is no row.
        assert_eq!(hit(&app, screen, area.x, area.y), None);
    }

    #[test]
    fn draws_the_navigator_grouped_by_workspace() {
        let mut app = two_agent_app();
        app.on_server(ServerMsg::WorkspaceAdded(octo_protocol::WorkspaceInfo {
            id: WorkspaceId(2),
            name: "website".into(),
            cwd: None,
            order: 2,
        }));
        let mut third = app.panes[0].info.clone();
        third.id = PaneId(3);
        third.workspace = WorkspaceId(2);
        third.name = "codex".into();
        app.on_server(ServerMsg::PaneAdded(third));
        command(&mut app, 'g');
        let mut term = Terminal::new(TestBackend::new(110, 12)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let rows: Vec<String> = (0..12).map(|y| row_text(&term, y)).collect();
        let top = rows.iter().position(|r| r.contains(" go to ")).unwrap();
        for (i, want) in ["1:main (current)", "claude", "shell", "2:website", "codex"]
            .iter()
            .enumerate()
        {
            let row = &rows[top + 1 + i];
            assert!(row.contains(want), "{want} not in {row}");
        }
    }

    #[test]
    fn hit_in_navigator_follows_the_scroll() {
        let mut app = many(9);
        command(&mut app, 'g');
        // Ten rows (a workspace and nine panes), six of them visible.
        let screen = Rect::new(0, 0, 120, 8);
        let pane = |id| Some(Target::NavigatorRow(NavRow::Pane(PaneId(id))));
        assert_eq!(
            hit(&app, screen, 60, 1),
            Some(Target::NavigatorRow(NavRow::Workspace(WorkspaceId(1))))
        );
        assert_eq!(hit(&app, screen, 60, 6), pane(5));
        for _ in 0..8 {
            app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        }
        assert_eq!(hit(&app, screen, 60, 1), pane(4));
        assert_eq!(hit(&app, screen, 60, 6), pane(9));
        assert_eq!(hit(&app, screen, 0, 0), Some(Target::NavigatorOutside));
    }

    #[test]
    fn draws_two_tiles_side_by_side() {
        let mut app = many(2);
        app.splits
            .as_mut()
            .unwrap()
            .split(PaneId(1), crate::split::Dir::Right, PaneId(2));
        let main = Rect::new(0, 0, 80, 20);
        let tiles = tile_areas(&app, main);
        assert_eq!(tiles.len(), 2);
        // One column between the tiles is the divider.
        assert_eq!(tiles[0].1, Rect::new(0, 0, 39, 1));
        assert_eq!(tiles[0].2, Rect::new(0, 1, 39, 19));
        assert_eq!(tiles[1].1, Rect::new(40, 0, 40, 1));
        let text = render(&app);
        assert!(text.contains("agent-1"));
        assert!(text.contains("agent-2"));
    }

    #[test]
    fn zoomed_draws_only_focused() {
        let mut app = many(2);
        command(&mut app, 'z');
        let tiles = tile_areas(&app, Rect::new(0, 0, 80, 20));
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].0, PaneId(1));
        assert_eq!(tiles[0].2, Rect::new(0, 1, 80, 19));
        // The sidebar lists every pane; only the focused one has a header.
        let text = render(&app);
        assert_eq!(text.matches("agent-1").count(), 2);
        assert_eq!(text.matches("agent-2").count(), 1);
    }

    fn palette_screen(app: &App, cols: u16, rows: u16) -> Vec<String> {
        let mut term = Terminal::new(TestBackend::new(cols, rows)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        (0..rows).map(|y| row_text(&term, y)).collect()
    }

    #[test]
    fn draws_the_palette_in_groups() {
        let mut app = two_agent_app();
        command(&mut app, ':');
        let rows = palette_screen(&app, 110, 24);
        let top = rows.iter().position(|r| r.contains(" palette ")).unwrap();
        let text = rows[top..].join("\n");
        let mut from = 0;
        // The focused agent comes after the other one.
        for want in [
            "Agents",
            "shell",
            "claude",
            "Workspaces",
            "1:main",
            "Commands",
            "New agent",
        ] {
            from += text[from..]
                .find(want)
                .unwrap_or_else(|| panic!("{want} not in order in {text}"));
        }
        let new_agent = rows.iter().find(|r| r.contains("New agent")).unwrap();
        assert!(new_agent.trim_end().ends_with("c │"), "{new_agent}");

        for c in "qqq".chars() {
            app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        let text = palette_screen(&app, 110, 24).join("\n");
        assert!(
            text.contains("qqq▏") && text.contains("no matches"),
            "{text}"
        );
    }

    #[test]
    fn hit_in_palette_follows_the_scroll() {
        let mut app = many(9);
        command(&mut app, ':');
        // Box rows 0..9: border, input, six list lines, border.
        let screen = Rect::new(0, 0, 80, 10);
        let pane = |id| Some(Target::PaletteRow(PaletteRow::Pane(PaneId(id))));
        // The "Agents" heading.
        assert_eq!(hit(&app, screen, 40, 2), None);
        assert_eq!(hit(&app, screen, 40, 3), pane(2));
        for _ in 0..8 {
            app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        }
        assert_eq!(hit(&app, screen, 40, 7), pane(1));
        let shown = palette_screen(&app, 80, 10);
        assert!(shown[7].contains("agent-1"), "{shown:?}");
        assert_eq!(hit(&app, screen, 0, 0), Some(Target::PaletteOutside));
    }

    #[test]
    fn palette_fits_tiny_screens() {
        let mut app = two_agent_app();
        command(&mut app, ':');
        for (cols, rows) in [(20, 6), (5, 3), (1, 1)] {
            palette_screen(&app, cols, rows);
            hit(&app, Rect::new(0, 0, cols, rows), 0, 0);
        }
    }

    fn draw_at(app: &App, width: u16, height: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        let buffer = term.backend().buffer();
        buffer
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<String>()
    }

    #[test]
    fn phone_view_shows_the_code_deadline_and_expiry() {
        use octo_protocol::WebPairCode;
        let mut app = worktree_app(AgentState::Idle, 1);
        app.mode = Mode::PhoneView;
        let pair = |expires_ms, reply| WebPairCode {
            url: "http://10.0.0.2:7878/pair?c=ab".into(),
            alt_url: None,
            reply,
            expires_ms,
        };
        let status = |pair, reply| {
            ServerMsg::Web(WebStatus {
                enabled: true,
                url: Some("http://10.0.0.2:7878/".into()),
                pair,
                reply,
                ..Default::default()
            })
        };
        let far = now_ms() + 3_600_000;
        app.on_server(status(Some(pair(far, false)), true));
        let live = draw_at(&app, 80, 40);
        assert!(live.contains("single use · expires"), "{live}");
        assert!(live.contains("read-only"), "{live}");
        app.on_server(status(Some(pair(far, true)), true));
        assert!(draw_at(&app, 80, 40).contains("can reply"));
        app.on_server(status(Some(pair(1, false)), false));
        let gone = draw_at(&app, 80, 40);
        assert!(gone.contains("code expired, press n"), "{gone}");
        assert!(gone.contains("replies are off in config"), "{gone}");
    }

    #[test]
    fn phone_devices_lists_them_or_says_none() {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.mode = Mode::PhoneDevices { selected: 0 };
        app.on_server(ServerMsg::Web(WebStatus {
            enabled: true,
            ..Default::default()
        }));
        assert!(draw_at(&app, 80, 24).contains("no paired devices"));
        app.on_server(ServerMsg::Web(WebStatus {
            enabled: true,
            devices: vec![octo_protocol::WebDevice {
                id: "1a2b3c4d".into(),
                name: "Android · Chrome".into(),
                created_ms: 0,
                last_seen_ms: now_ms(),
                reply: true,
            }],
            ..Default::default()
        }));
        let out = draw_at(&app, 80, 24);
        assert!(out.contains("Android · Chrome"), "{out}");
        assert!(out.contains("1a2b3c4d"), "{out}");
        assert!(out.contains("reply"), "{out}");
        assert!(out.contains("just now"), "{out}");
    }

    fn workspace(id: u32, name: &str) -> octo_protocol::WorkspaceInfo {
        octo_protocol::WorkspaceInfo {
            id: WorkspaceId(id),
            name: name.into(),
            cwd: None,
            order: id,
        }
    }

    #[test]
    fn workspace_cards_layout() {
        let mut app = many(2);
        let screen = Rect::new(0, 0, 200, 50);
        assert_eq!(workspace_cols(&app, screen), 0);

        app.on_server(ServerMsg::WorkspaceAdded(workspace(2, "api")));
        assert_eq!(workspace_cols(&app, screen), 2);
        let cards = workspace_grid(&app, screen).unwrap().cards(0);
        let above = board_area(&app, screen);
        for (_, card) in cards {
            assert_eq!((card.width, card.height), WORKSPACE_CARD_MAX);
            assert_eq!(above.intersection(card), card);
        }
        // Too small for even one card.
        assert_eq!(workspace_cols(&app, Rect::new(0, 0, 30, 20)), 0);
    }

    #[test]
    fn workspace_cards_draw() {
        let mut app = many(4);
        app.home = Some("/home/me".into());
        app.panes[2].info.cwd = Some("/elsewhere".into());
        for pane in &mut app.panes[..2] {
            pane.info.changes = Some(DiffStat {
                files: 1,
                insertions: 3,
                deletions: 1,
            });
        }
        let mut ws = workspace(2, "api");
        ws.cwd = Some("/home/me/code/api".into());
        app.on_server(ServerMsg::WorkspaceAdded(ws));
        assert!(
            app.splits
                .as_mut()
                .unwrap()
                .split(PaneId(1), Dir::Right, PaneId(2))
        );
        app.workspace_cols = 2;
        app.mode = Mode::WorkspaceCards {
            selected: WorkspaceId(1),
        };

        let text = screen(&app, 140, 30);
        let row = |what: &str| {
            text.lines()
                .find(|l| l.contains(what))
                .unwrap_or_else(|| panic!("no {what:?} in\n{text}"))
        };
        assert!(row("1 main").contains("(current)"), "{text}");
        assert!(row("1 main").contains("2 api"), "{text}");
        // Both splits side by side, the other two panes under them.
        assert!(row("agent-1").contains("agent-2"), "{text}");
        row("+ ○ ○");
        row("no agents yet");
        assert!(row("+6 −2").contains("~/code/api"), "{text}");

        // The smallest card: tiles too low for a border still show.
        app.splits = Some(Splits::new(PaneId(1)));
        assert!(
            app.splits
                .as_mut()
                .unwrap()
                .split(PaneId(1), Dir::Down, PaneId(2))
        );
        let text = screen(&app, 72, 8);
        assert!(text.contains("○ agent-1"), "{text}");
        assert!(text.contains("○ agent-2"), "{text}");
        assert!(text.contains("+ ○ ○"), "{text}");
        assert!(text.contains("+6 −2"), "{text}");
    }

    #[test]
    fn workspace_cards_show_what_agents_do() {
        let mut app = many(2);
        app.on_server(ServerMsg::WorkspaceAdded(workspace(2, "api")));
        assert!(
            app.splits
                .as_mut()
                .unwrap()
                .split(PaneId(1), Dir::Right, PaneId(2))
        );
        app.panes[0].info.state = AgentState::Waiting;
        set_activity(&mut app, ActivityKind::Permission, "Allow Bash: ls");
        app.on_server(ServerMsg::Output {
            pane: PaneId(2),
            seq: 1,
            data: b"tests green\r\n".to_vec(),
        });
        app.workspace_cols = 2;
        app.mode = Mode::WorkspaceCards {
            selected: WorkspaceId(1),
        };

        // Under the names, side by side: the activity, else the last line.
        let text = screen(&app, 140, 30);
        let lines: Vec<&str> = text.lines().collect();
        let names = lines.iter().position(|l| l.contains("agent-1")).unwrap();
        assert!(lines[names + 1].contains("Allow Bash: ls"), "{text}");
        assert!(lines[names + 1].contains("tests green"), "{text}");
    }

    #[test]
    fn workspace_cards_count_states() {
        let mut app = many(3);
        app.on_server(ServerMsg::WorkspaceAdded(workspace(2, "api")));
        app.panes[0].info.state = AgentState::Working;
        app.panes[1].info.state = AgentState::Waiting;
        app.workspace_cols = 2;
        app.mode = Mode::WorkspaceCards {
            selected: WorkspaceId(1),
        };
        // Agents in no tile count too.
        let text = screen(&app, 140, 30);
        let title = text.lines().find(|l| l.contains("1 main")).unwrap();
        assert!(
            title.contains("● 1 waiting  ● 1 working  ● 1 idle"),
            "{text}"
        );

        // The name wins when there is no room for both.
        app.workspaces[0].name = "a-really-long-workspace-name-to-show".into();
        let text = screen(&app, 72, 8);
        let title = text.lines().find(|l| l.contains("1 a-really")).unwrap();
        assert!(title.contains("(current)"), "{text}");
        assert!(!title.contains("● 1"), "{text}");
    }

    #[test]
    fn workspace_cards_mouse() {
        let mut app = many(1);
        for (id, name) in [(2, "api"), (3, "web"), (4, "docs")] {
            app.on_server(ServerMsg::WorkspaceAdded(workspace(id, name)));
        }
        let screen = Rect::new(0, 0, 200, 50);
        app.workspace_cols = workspace_cols(&app, screen);
        assert_eq!(app.workspace_cols, 2);
        let cards = |id| Mode::WorkspaceCards {
            selected: WorkspaceId(id),
        };
        let mouse = |app: &mut App, kind, col, row| {
            let ev = MouseEvent {
                kind,
                column: col,
                row,
                modifiers: KeyModifiers::NONE,
            };
            let target = hit(app, screen, col, row);
            app.on_mouse(ev, target);
        };
        let click = MouseEventKind::Down(MouseButton::Left);
        app.mode = cards(1);

        mouse(&mut app, MouseEventKind::ScrollDown, 0, 0);
        assert_eq!(app.mode, cards(3));
        mouse(&mut app, MouseEventKind::ScrollUp, 0, 0);
        assert_eq!(app.mode, cards(1));

        let grid = workspace_grid(&app, screen).unwrap();
        let (_, second) = grid.cards(0)[1];
        assert_eq!(
            hit(&app, screen, second.x, second.y),
            Some(Target::WorkspaceCard(WorkspaceId(2)))
        );
        mouse(&mut app, click, second.x, second.y);
        assert_eq!((&app.mode, app.current), (&Mode::Normal, WorkspaceId(2)));

        app.mode = cards(2);
        mouse(&mut app, click, 0, 0);
        assert_eq!((&app.mode, app.current), (&Mode::Normal, WorkspaceId(2)));
    }
}
