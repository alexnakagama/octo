//! The workspace bar.

use octo_protocol::WorkspaceId;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Span;
use ratatui::widgets::{Block, Paragraph};

use super::text::{truncate_start, width};
use crate::app::{App, Mode, PromptFor};

/// The text of a workspace's bar entry: `N:name`, plus `●k` when `k` of its
/// panes wait on the user.
/// While it is being renamed the entry is the input, cut to fit `room`.
pub(super) fn bar_label(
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
pub(super) fn bar_entries(app: &App, bar: Rect) -> Vec<(WorkspaceId, Rect)> {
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

pub(super) fn draw_bar(f: &mut Frame, app: &App, bar: Rect) {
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
