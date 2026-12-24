//! The file activity view and the digest of what happened while away.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, List, ListItem, ListState, Paragraph};

use super::dialogs::overlay_block;
use super::labels::{display_name, profile_icon, state_glyph};
use super::overview::overview_area;
use super::text::{printable, truncate, truncate_start, width};
use crate::age::age_label;
use crate::app::App;
use crate::files;

/// Whether the file view heads each workspace's rows with its name.
fn files_sectioned(rows: &[files::FileRow]) -> bool {
    rows.first().map(|r| r.workspace) != rows.last().map(|r| r.workspace)
}

/// Where the file view goes: room for its rows and section heads.
pub(super) fn files_area(screen: Rect, rows: &[files::FileRow]) -> Rect {
    let heads = if files_sectioned(rows) {
        rows.chunk_by(|a, b| a.workspace == b.workspace).count()
    } else {
        0
    };
    overview_area(screen, (rows.len() + heads).max(1))
}

/// The files being changed, who changed each and how long ago.
pub(super) fn draw_files(f: &mut Frame, app: &App, selected: usize) {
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
pub(super) fn draw_away(f: &mut Frame, app: &App, selected: usize) {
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
