//! Selecting text in a pane with the mouse.
//!
//! A selection owns a frozen copy of the pane's screen, so output arriving
//! during the drag doesn't move the text under the pointer. Its ends are lines
//! of that copy's history (0 is the oldest) rather than screen rows, so it can
//! be longer than the pane.

use octo_protocol::PaneId;

/// A position in the history. Ordered by line, then column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Point {
    line: usize,
    col: u16,
}

/// The edge the pointer was dragged past.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Top,
    Bottom,
}

pub struct Selection {
    pane: PaneId,
    screen: vt100::Screen,
    /// Top-left of the pane's terminal area on screen.
    origin: (u16, u16),
    anchor: Point,
    head: Point,
    /// The pointer's last cell, relative to the pane, as (column, row).
    pointer: (u16, u16),
    past: Option<Edge>,
    /// The end has left the anchor at least once.
    dragged: bool,
}

impl Selection {
    /// Starts at the screen position (`col`, `row`) of a pane whose terminal
    /// area has its top-left at `origin`.
    pub fn new(
        pane: PaneId,
        screen: vt100::Screen,
        origin: (u16, u16),
        col: u16,
        row: u16,
    ) -> Self {
        let mut sel = Selection {
            pane,
            screen,
            origin,
            anchor: Point { line: 0, col: 0 },
            head: Point { line: 0, col: 0 },
            pointer: (0, 0),
            past: None,
            dragged: false,
        };
        sel.pointer = sel.clamp(col, row);
        sel.anchor = sel.point(sel.pointer);
        sel.head = sel.anchor;
        sel
    }

    pub fn pane(&self) -> PaneId {
        self.pane
    }

    /// Moves the end to the screen position (`col`, `row`), kept inside the
    /// pane.
    pub fn drag_to(&mut self, col: u16, row: u16) {
        let (rows, _) = self.size();
        self.past = if row < self.origin.1 {
            Some(Edge::Top)
        } else if row - self.origin.1 >= rows {
            Some(Edge::Bottom)
        } else {
            None
        };
        self.pointer = self.clamp(col, row);
        self.follow_pointer();
    }

    /// Moves the view by `delta` rows (positive goes back in history); the end
    /// stays under the pointer.
    pub fn scroll_by(&mut self, delta: isize) {
        let offset = self.screen.scrollback().saturating_add_signed(delta);
        self.screen.set_scrollback(offset);
        self.follow_pointer();
    }

    /// Scrolls one line towards the edge the pointer is past, if any.
    pub fn autoscroll(&mut self) {
        match self.past {
            Some(Edge::Top) => self.scroll_by(1),
            Some(Edge::Bottom) => self.scroll_by(-1),
            None => {}
        }
    }

    /// The frozen screen, scrolled as the selection is.
    pub fn screen(&self) -> &vt100::Screen {
        &self.screen
    }

    /// Whether the cell at this screen position is visible and selected.
    pub fn contains(&self, col: u16, row: u16) -> bool {
        let (rows, cols) = self.size();
        let (Some(col), Some(row)) = (
            col.checked_sub(self.origin.0),
            row.checked_sub(self.origin.1),
        ) else {
            return false;
        };
        if !self.dragged || col >= cols || row >= rows {
            return false;
        }
        // Both halves of a wide char are selected together.
        let (first, last) = match self.screen.cell(row, col) {
            Some(c) if c.is_wide_continuation() => (col.saturating_sub(1), col),
            Some(c) if c.is_wide() => (col, col + 1),
            _ => (col, col),
        };
        let line = self.top() + usize::from(row);
        let (start, end) = self.ends();
        Point { line, col: last } >= start && Point { line, col: first } <= end
    }

    /// The selected text: wrapped rows joined, trailing blanks trimmed.
    /// `None` if never dragged or blank.
    pub fn text(&self) -> Option<String> {
        if !self.dragged {
            return None;
        }
        let (rows, cols) = self.size();
        let (start, end) = self.ends();
        let mut view = self.screen.clone();
        let history = view.scrollback_len();
        let mut text = String::new();
        for line in start.line..=end.line {
            view.set_scrollback(history.saturating_sub(line));
            let row = line - (history - view.scrollback());
            let Ok(row) = u16::try_from(row) else { break };
            if row >= rows {
                break;
            }
            let mut from = if line == start.line { start.col } else { 0 };
            let to = if line == end.line { end.col } else { cols - 1 };
            if view
                .cell(row, from)
                .is_some_and(|c| c.is_wide_continuation())
            {
                from = from.saturating_sub(1);
            }
            for col in from..=to {
                match view.cell(row, col) {
                    Some(c) if c.is_wide_continuation() => {}
                    Some(c) if c.has_contents() => text.push_str(c.contents()),
                    _ => text.push(' '),
                }
            }
            if !view.row_wrapped(row) && line != end.line {
                text.truncate(text.trim_end_matches(' ').len());
                text.push('\n');
            }
        }
        text.truncate(text.trim_end().len());
        (!text.is_empty()).then_some(text)
    }

    fn size(&self) -> (u16, u16) {
        let (rows, cols) = self.screen.size();
        (rows.get(), cols.get())
    }

    /// The history line at the top of the view.
    fn top(&self) -> usize {
        self.screen.scrollback_len() - self.screen.scrollback()
    }

    fn clamp(&self, col: u16, row: u16) -> (u16, u16) {
        let (rows, cols) = self.size();
        (
            col.saturating_sub(self.origin.0).min(cols - 1),
            row.saturating_sub(self.origin.1).min(rows - 1),
        )
    }

    fn point(&self, (col, row): (u16, u16)) -> Point {
        Point {
            line: self.top() + usize::from(row),
            col,
        }
    }

    fn follow_pointer(&mut self) {
        self.head = self.point(self.pointer);
        self.dragged |= self.head != self.anchor;
    }

    fn ends(&self) -> (Point, Point) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use super::*;

    const ORIGIN: (u16, u16) = (10, 5);

    /// A selection pressed at the pane cell (`col`, `row`).
    fn press(rows: u16, cols: u16, data: &[u8], col: u16, row: u16) -> Selection {
        let nz = |v| NonZeroU16::new(v).unwrap();
        let mut p = vt100::Parser::new(nz(rows), nz(cols), 100);
        p.process(data);
        Selection::new(
            PaneId(1),
            p.screen().clone(),
            ORIGIN,
            ORIGIN.0 + col,
            ORIGIN.1 + row,
        )
    }

    fn drag(sel: &mut Selection, col: u16, row: u16) {
        sel.drag_to(ORIGIN.0 + col, ORIGIN.1 + row);
    }

    fn has(sel: &Selection, col: u16, row: u16) -> bool {
        sel.contains(ORIGIN.0 + col, ORIGIN.1 + row)
    }

    #[test]
    fn press_without_drag_selects_nothing() {
        let mut sel = press(2, 10, b"hello", 1, 0);
        drag(&mut sel, 1, 0);
        assert_eq!(sel.text(), None);
        assert!(!has(&sel, 1, 0));
    }

    #[test]
    fn blank_selection_has_no_text() {
        let mut sel = press(2, 10, b"", 0, 0);
        drag(&mut sel, 5, 1);
        assert_eq!(sel.text(), None);
    }

    #[test]
    fn backwards_drag_trims_each_line() {
        let mut sel = press(3, 10, b"one\r\ntwo\r\nthree", 2, 2);
        drag(&mut sel, 1, 0);
        assert_eq!(sel.text().as_deref(), Some("ne\ntwo\nthr"));
        assert!(has(&sel, 1, 0) && has(&sel, 9, 0) && has(&sel, 2, 2));
        assert!(!has(&sel, 0, 0) && !has(&sel, 3, 2));
    }

    #[test]
    fn wrapped_row_is_joined() {
        let mut sel = press(3, 4, b"abc defg", 0, 0);
        drag(&mut sel, 3, 1);
        assert_eq!(sel.text().as_deref(), Some("abc defg"));
    }

    #[test]
    fn wide_chars_are_taken_whole_at_both_ends() {
        // Cells: 世 at 0-1, x at 2, 界 at 3-4.
        let mut sel = press(1, 8, "\u{4e16}x\u{754c}".as_bytes(), 1, 0);
        drag(&mut sel, 3, 0);
        assert_eq!(sel.text().as_deref(), Some("\u{4e16}x\u{754c}"));
        assert!(has(&sel, 0, 0) && has(&sel, 4, 0));
        assert!(!has(&sel, 5, 0));
    }

    #[test]
    fn selection_longer_than_the_screen() {
        let mut sel = press(2, 10, b"1\r\n2\r\n3\r\n4\r\n5", 0, 1);
        sel.drag_to(ORIGIN.0, ORIGIN.1 - 1);
        for _ in 0..10 {
            sel.autoscroll();
        }
        assert_eq!(sel.screen().scrollback(), 3);
        assert_eq!(sel.text().as_deref(), Some("1\n2\n3\n4\n5"));
        sel.scroll_by(-1);
        assert_eq!(sel.text().as_deref(), Some("2\n3\n4\n5"));
    }

    #[test]
    fn drag_outside_the_pane_is_clamped() {
        let mut sel = press(2, 6, b"abc\r\ndef", 1, 0);
        sel.drag_to(0, ORIGIN.1 + 40);
        assert_eq!(sel.text().as_deref(), Some("bc\nd"));
        sel.drag_to(200, ORIGIN.1);
        assert_eq!(sel.text().as_deref(), Some("bc"));
        assert!(!sel.contains(0, 0));
        assert!(!has(&sel, 6, 0));
    }
}
