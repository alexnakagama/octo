//! The overview: cards, or a list on a small screen.

use std::cmp::Reverse;

use octo_protocol::{AgentState, PaneId, PaneInfo};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, ListState, Paragraph};

use super::dialogs::{draw_input_dialog, overlay_block};
use super::labels::{
    display_name, pr_color, pr_or_issue_label, profile_icon, queue_badge, state_age, state_glyph,
};
use super::layout::layout;
use super::text::{hints, printable, truncate, truncate_start, width};
use crate::age::age_label;
use crate::app::{App, PaneEntry, ReplyKind};
use crate::cards::Grid;
use crate::widget::TermView;
use crate::{cards, subagents, todo, usage};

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

/// The overview overlay for `n` rows, centered on `screen`.
pub(super) fn overview_area(screen: Rect, n: usize) -> Rect {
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

/// Every agent, waiting ones first (oldest first), then the rest: a card each,
/// or a row each when the screen is too small for cards.
pub(super) fn draw_overview(f: &mut Frame, app: &App, selected: usize) {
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
    let area = overview_area(f.area(), order.len().max(1));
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
    if items.is_empty() {
        let empty = Paragraph::new(" no agents")
            .style(Style::default().fg(app.theme().muted))
            .block(overlay_block(&app.theme()).title(" overview "));
        f.render_widget(Clear, area);
        f.render_widget(empty, area);
        return;
    }
    let list = List::new(items)
        .block(overlay_block(&app.theme()).title(" overview "))
        .highlight_style(Style::default().bg(app.theme().selection).bold());
    let mut state = ListState::default().with_selected(Some(selected));
    f.render_widget(Clear, area);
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
pub(super) fn draw_card(f: &mut Frame, app: &App, entry: &PaneEntry, selected: bool, area: Rect) {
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
