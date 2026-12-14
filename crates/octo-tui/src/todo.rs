//! How an agent's todo progress is drawn: `▰▰▰▱▱ 3/5 · Writing tests`.

use octo_protocol::TodoProgress;
use ratatui::style::Stylize;
use ratatui::text::Span;

use crate::theme::Theme;
use crate::view::{printable, truncate, width};

/// Cells in the bar drawn by [`spans`].
const CELLS: usize = 5;

/// `▰▰▰▱▱`: the share of the items done, in `cells` cells. A cell fills only
/// once its whole share is done, so the bar is full only when all are.
pub fn bar(p: &TodoProgress, cells: usize) -> String {
    let total = usize::from(p.total).max(1);
    let full = (usize::from(p.done) * cells / total).min(cells);
    format!("{}{}", "▰".repeat(full), "▱".repeat(cells - full))
}

/// `3/5`, or `✓ 5/5` when all are done.
pub fn count(p: &TodoProgress) -> String {
    let check = if p.done == p.total { "✓ " } else { "" };
    format!("{check}{}/{}", p.done, p.total)
}

/// Bar, count and current item in at most `room` columns. The item is cut, then
/// dropped; then the bar goes. Empty if not even the count fits.
pub fn spans(p: &TodoProgress, room: usize, theme: &Theme) -> Vec<Span<'static>> {
    /// Below this the current item says too little to show.
    const MIN_CURRENT: usize = 6;
    let count = count(p);
    let color = if p.done == p.total {
        theme.ok
    } else {
        theme.text
    };
    let mut used = width(&count);
    if used > room {
        return Vec::new();
    }
    let mut spans = Vec::new();
    let bar = bar(p, CELLS);
    let has_bar = used + width(&bar) < room;
    if has_bar {
        used += width(&bar) + 1;
        spans.push(Span::raw(bar).fg(theme.accent));
        spans.push(Span::raw(" "));
    }
    spans.push(Span::raw(count).fg(color));
    if let Some(current) = p.current.as_deref().filter(|_| has_bar) {
        let left = room.saturating_sub(used + width(" · "));
        let current = printable(current);
        if left >= width(&current).min(MIN_CURRENT) && left > 0 {
            spans.push(Span::raw(" · ").fg(theme.muted));
            spans.push(Span::raw(truncate(&current, left)).fg(theme.muted));
        }
    }
    spans
}

/// Short bar and count of an unfinished list in at most `room` columns. The bar
/// goes first. Empty if the list is finished or not even the count fits.
pub fn compact(p: &TodoProgress, room: usize, theme: &Theme) -> Vec<Span<'static>> {
    let count = count(p);
    if p.done >= p.total || width(&count) > room {
        return Vec::new();
    }
    let mut spans = Vec::new();
    let bar = bar(p, 3);
    if width(&bar) + 1 + width(&count) <= room {
        spans.push(Span::raw(bar).fg(theme.accent));
        spans.push(Span::raw(" "));
    }
    spans.push(Span::raw(count).fg(theme.muted));
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(done: u16, total: u16, current: Option<&str>) -> TodoProgress {
        TodoProgress {
            done,
            total,
            current: current.map(str::to_owned),
        }
    }

    fn text(p: &TodoProgress, room: usize) -> String {
        spans(p, room, &Theme::default())
            .iter()
            .map(|s| s.content.as_ref())
            .collect()
    }

    #[test]
    fn bar_fills_whole_shares() {
        assert_eq!(bar(&progress(0, 5, None), 5), "▱▱▱▱▱");
        assert_eq!(bar(&progress(3, 5, None), 5), "▰▰▰▱▱");
        assert_eq!(bar(&progress(99, 100, None), 5), "▰▰▰▰▱");
        assert_eq!(bar(&progress(7, 7, None), 5), "▰▰▰▰▰");
        assert_eq!(bar(&progress(0, 0, None), 3), "▱▱▱");
    }

    #[test]
    fn count_marks_a_finished_list() {
        assert_eq!(count(&progress(3, 5, None)), "3/5");
        assert_eq!(count(&progress(5, 5, None)), "✓ 5/5");
    }

    #[test]
    fn spans_drop_the_current_item_then_the_bar() {
        let p = progress(3, 5, Some("Writing tests"));
        assert_eq!(text(&p, 40), "▰▰▰▱▱ 3/5 · Writing tests");
        assert_eq!(text(&p, 20), "▰▰▰▱▱ 3/5 · Writing…");
        assert_eq!(text(&p, 17), "▰▰▰▱▱ 3/5");
        assert_eq!(text(&p, 9), "▰▰▰▱▱ 3/5");
        assert_eq!(text(&p, 8), "3/5");
        assert_eq!(text(&p, 3), "3/5");
        assert_eq!(text(&p, 2), "");
    }

    #[test]
    fn compact_drops_the_bar_and_hides_a_finished_list() {
        let text = |p: &TodoProgress, room| -> String {
            compact(p, room, &Theme::default())
                .iter()
                .map(|s| s.content.as_ref())
                .collect()
        };
        let p = progress(2, 5, Some("Writing tests"));
        assert_eq!(text(&p, 40), "▰▱▱ 2/5");
        assert_eq!(text(&p, 7), "▰▱▱ 2/5");
        assert_eq!(text(&p, 6), "2/5");
        assert_eq!(text(&p, 3), "2/5");
        assert_eq!(text(&p, 2), "");
        assert_eq!(text(&progress(5, 5, None), 40), "");
    }
}
