//! The list of workspaces and their agents.

use octo_protocol::{PaneId, WorkspaceId};
use ratatui::Frame;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, List, ListItem, ListState};

use super::dialogs::overlay_block;
use super::labels::{display_name, state_glyph};
use super::overview::overview_area;
use super::text::truncate;
use super::workspace_bar::bar_label;
use crate::app::{App, NavRow};

/// The index of `selected` in the navigator and the first row shown when only
/// `height` fit. Used for both drawing and hit-testing.
pub(super) fn navigator_scroll(rows: &[NavRow], selected: NavRow, height: u16) -> (usize, usize) {
    let at = rows.iter().position(|&r| r == selected).unwrap_or(0);
    (at, (at + 1).saturating_sub(usize::from(height)))
}

/// Every workspace with its panes below it.
pub(super) fn draw_navigator(f: &mut Frame, app: &App, selected: NavRow) {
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

pub(super) fn navigator_workspace(app: &App, id: WorkspaceId) -> Line<'static> {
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
