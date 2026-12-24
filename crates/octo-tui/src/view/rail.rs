//! The rail: the sidebar on a narrow screen.

use octo_protocol::{AgentState, PaneId};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::labels::{pulse_style, sidebar_glyph, state_glyph};
use super::sidebar::{draw_drop_marker, edge_style, group_label, sidebar_block, sidebar_marks};
use crate::app::{App, SidebarGroup, SidebarOrder};

pub(super) fn draw_rail(f: &mut Frame, app: &App, area: Rect) {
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

/// One line of the rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RailRow {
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
pub(super) fn rail_rows(app: &App, inner: Rect) -> Vec<(RailRow, Rect)> {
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
