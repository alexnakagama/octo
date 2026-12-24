//! Toasts.

use std::time::Instant;

use octo_protocol::AgentState;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use super::dialogs::overlay_block;
use super::labels::state_glyph;
use super::text::{truncate, width};
use crate::app::{App, FLASH_FOR};
use crate::review;
use crate::toast::{Toast, ToastKind};

/// Most lines of text in a toast.
const TOAST_LINES: usize = 8;

/// Where each toast goes, with its index in [`App::toasts`]: stacked from the
/// top-right of `main`, leaving out those there are no rows for.
pub fn toast_areas(app: &App, main: Rect) -> Vec<(usize, Rect)> {
    let mut areas = Vec::new();
    let mut y = main.y;
    for (i, t) in app.toasts.iter().enumerate() {
        let wanted = u16::try_from(width(&t.text).saturating_add(4)).unwrap_or(u16::MAX);
        let w = wanted.min(main.width / 2);
        let rows = toast_rows(t, w, main.height).len();
        let h = u16::try_from(rows).unwrap_or(u16::MAX).saturating_add(2);
        if h > main.bottom().saturating_sub(y) {
            break;
        }
        areas.push((i, Rect::new(main.right() - w, y, w, h)));
        y += h;
    }
    areas
}

/// The text of a toast `w` columns wide on `height` rows, one string per line.
/// A warning wraps, so that its reason isn't cut off; the rest take one line.
fn toast_rows(t: &Toast, w: u16, height: u16) -> Vec<String> {
    // Borders, the glyph and the space after it.
    let room = usize::from(w.saturating_sub(4));
    if t.kind != ToastKind::Warn {
        return vec![truncate(&t.text, room)];
    }
    let max = TOAST_LINES
        .min(usize::from(height.saturating_sub(2)))
        .max(1);
    let mut rows = review::wrap(t.text.trim_end(), room);
    if rows.len() > max {
        rows.truncate(max);
        if let Some(last) = rows.last_mut() {
            *last = truncate(&format!("{last}…"), room);
        }
    }
    rows
}

pub(super) fn draw_toasts(f: &mut Frame, app: &App, main: Rect) {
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
        let lines: Vec<Line> = toast_rows(t, area.width, main.height)
            .into_iter()
            .enumerate()
            .map(|(row, text)| {
                let mark = if row == 0 { glyph } else { " " };
                Line::from(vec![
                    Span::styled(mark, Style::default().fg(color)),
                    Span::raw(" "),
                    Span::raw(text),
                ])
            })
            .collect();
        f.render_widget(Clear, area);
        f.render_widget(block, area);
        f.render_widget(Paragraph::new(lines), inner);
    }
}
