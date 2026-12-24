//! The keys shown after the prefix.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use super::dialogs::overlay_block;
use crate::app::App;
use crate::commands::{Entry, GROUPS, Group};
use crate::theme::Theme;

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
pub(super) fn draw_prefix_menu(f: &mut Frame, app: &App, status: Rect) {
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
