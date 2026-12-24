//! The pull request preview and the catch-up view.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;
use ratatui::widgets::{Clear, Padding, Paragraph};

use super::dialogs::overlay_block;
use super::labels::display_name;
use crate::app::App;
use crate::{catch_up, review};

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

pub(super) fn draw_pr_preview(f: &mut Frame, app: &App) {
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

pub(super) fn draw_catch_up(f: &mut Frame, app: &App) {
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
