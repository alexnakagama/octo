//! The file panel of the diff view.

use std::collections::HashSet;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use super::text::{printable, truncate_start, width};
use crate::app::{App, DiffView};
use crate::review::Comment;
use crate::theme::Theme;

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
pub(super) fn draw_file_panel(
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
