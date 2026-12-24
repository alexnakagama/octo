//! The sidebar.

use octo_protocol::{DiffStat, PaneId, PaneInfo};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};

use super::labels::{
    display_name, glyph_pulse, pr_color, pr_or_issue_label, profile_icon, pulse_style, queue_badge,
    shared_files, sidebar_glyph,
};
use super::text::{printable, tilde, truncate, truncate_start, width};
use crate::app::{App, Mode, PaneEntry, PromptFor, SidebarGroup, SidebarOrder, is_shell};
use crate::theme::Theme;
use crate::{subagents, summary, todo, usage};

/// The sidebar's frame. Drawing and hit-testing share it: the title takes a row.
pub(super) fn sidebar_block() -> Block<'static> {
    Block::default().borders(Borders::RIGHT).title_top("")
}

/// The sidebar's right edge stands out while it is dragged.
pub(super) fn edge_style(app: &App) -> Style {
    let theme = app.theme();
    let color = if app.sidebar_resize.is_some() {
        theme.accent
    } else {
        theme.border
    };
    Style::default().fg(color)
}

pub(super) fn draw_sidebar(f: &mut Frame, app: &App, area: Rect) {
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
pub(super) fn draw_drop_marker(f: &mut Frame, app: &App, pane: PaneId, rect: Rect) {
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

/// A group's heading text and color.
pub(super) fn group_label(theme: &Theme, group: SidebarGroup) -> (&'static str, Color) {
    match group {
        SidebarGroup::Pinned => (" PINNED", theme.accent),
        SidebarGroup::NeedsYou => (" NEEDS YOU", theme.waiting),
        SidebarGroup::Working => (" WORKING", theme.working),
        SidebarGroup::Quiet => (" QUIET", theme.muted),
    }
}

/// A group's name and how many agents are in it, with a rule between them if
/// there is room.
pub(super) fn sidebar_heading(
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
pub(super) enum SidebarRow {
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
pub(super) fn sidebar_rows(app: &App, inner: Rect) -> Vec<(SidebarRow, Rect)> {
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
pub(super) fn summary_area(rows: &[(SidebarRow, Rect)], inner: Rect) -> Option<Rect> {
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

/// The grouped sidebar, in the roomiest layout that fits: two-line entries with
/// a blank row between groups, then without; then one line each; with no room
/// for the headings either, a plain list. Entries are all as tall as each other,
/// so neither a state nor the focus resizes one.
fn grouped_rows(app: &App, inner: Rect) -> Vec<(SidebarRow, Rect)> {
    let groups = app.sidebar_groups();
    // The blank rows between groups and the height of the entries.
    for (gap, height) in [(1, 2), (0, 2), (0, 1)] {
        let mut rows = Vec::new();
        let mut y = 0;
        for (i, (group, ids)) in groups.iter().enumerate() {
            if i > 0 {
                y += gap;
            }
            rows.push((SidebarRow::Heading(*group, ids.len()), y, 1));
            y += 1;
            for &id in ids {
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

/// What leads an entry's lines: a full bar marks the focused agent; a thin one
/// on the first line, agents that are on screen in a split but not focused.
pub(super) fn sidebar_marks(app: &App, pane: PaneId) -> (Span<'static>, Span<'static>) {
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

/// The blocks in a tile header's ratio bar.
const BAR: usize = 5;

/// How many of the [`BAR`] blocks stand for added lines. A side with any lines
/// gets at least one block.
pub(super) fn ratio_blocks(c: DiffStat) -> usize {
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
pub(super) fn change_spans(c: Option<DiffStat>, room: usize, theme: &Theme) -> Vec<Span<'static>> {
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

pub(super) fn sidebar_entry(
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
/// state word; nor a number. The name and the badges, then with a `height` of 2
/// what the agent is doing. The context gauge is on the second line; an entry
/// without one ends with the percentage instead.
pub(super) fn grouped_entry(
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
        let (badges, used) = sidebar_badges(app, &p.info, pad, tree);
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
        lines.push(sidebar_line2(app, &p.info, bar, 2, total));
    }
    lines
}

/// What the agent is doing, else the folder a shell is in, else the title, in
/// `room` columns.
fn sidebar_status(app: &App, info: &PaneInfo, room: usize) -> String {
    if let Some(activity) = &info.activity {
        return truncate(&activity.text, room);
    }
    if let Some(cwd) = info.cwd.as_deref().filter(|_| is_shell(info)) {
        // The end of a path says the most.
        return truncate_start(&printable(&tilde(app.home.as_deref(), cwd)), room);
    }
    truncate(info.title.as_deref().unwrap_or_default(), room)
}

/// An entry's second line, `indent` columns after the bar: the progress of an
/// unfinished todo list, then [`sidebar_status`] in the room that is left.
pub(super) fn sidebar_line2(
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
    let status = sidebar_status(app, info, room.saturating_sub(used + gap));
    let pad = room.saturating_sub(width(&status) + used);
    spans.push(Span::raw(status).fg(theme.muted));
    if used > 0 {
        spans.push(Span::raw(" ".repeat(pad)));
        spans.extend(usage);
    }
    Line::from(spans)
}
