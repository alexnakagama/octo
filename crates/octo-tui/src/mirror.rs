//! Client-side copy of a pane's screen, rebuilt from snapshots and output
//! (ADR 0002).

use std::borrow::Cow;
use std::num::NonZeroU16;

use octo_protocol::Size;

use crate::search::{Hit, Query};

/// Scrollback kept per pane on the client.
const SCROLLBACK: usize = 2000;

fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v).unwrap_or(NonZeroU16::MIN)
}

pub struct PaneMirror {
    parser: vt100::Parser,
    seq: u64,
}

impl PaneMirror {
    pub fn new(size: Size) -> Self {
        PaneMirror {
            parser: vt100::Parser::new(nz(size.rows), nz(size.cols), SCROLLBACK),
            seq: 0,
        }
    }

    /// Replaces the screen with a snapshot taken at `seq`.
    /// The scroll position is kept, as far as the new history allows.
    pub fn reset(&mut self, size: Size, seq: u64, data: &[u8]) {
        let offset = self.scroll_offset();
        *self = PaneMirror::new(size);
        self.parser.process(data);
        self.seq = seq;
        self.scroll_to(offset);
    }

    /// Applies output in order; ignores anything at or before the current seq.
    pub fn apply(&mut self, seq: u64, data: &[u8]) {
        if seq > self.seq {
            self.parser.process(data);
            self.seq = seq;
        }
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    /// Moves the view by `delta` rows; positive goes back in history.
    pub fn scroll_by(&mut self, delta: isize) {
        self.scroll_to(self.scroll_offset().saturating_add_signed(delta));
    }

    /// Shows the screen `offset` rows above the live one (0 is live).
    pub fn scroll_to(&mut self, offset: usize) {
        // vt100 clamps to the history length.
        self.parser.screen_mut().set_scrollback(offset);
    }

    pub fn scroll_offset(&self) -> usize {
        self.parser.screen().scrollback()
    }

    pub fn scrollback_len(&self) -> usize {
        self.parser.screen().scrollback_len()
    }

    /// Every match in the history and on the screen, oldest first. The scroll
    /// position is left as it was.
    pub fn find(&mut self, query: &Query) -> Vec<Hit> {
        let offset = self.scroll_offset();
        let history = self.scrollback_len();
        let rows = self.screen().size().0.get();
        let mut hits = Vec::new();
        // The first line not searched yet.
        let mut next = 0;
        while next < history + usize::from(rows) {
            self.scroll_to(history.saturating_sub(next));
            let top = history - self.scroll_offset();
            // The last page overlaps the one before it.
            for row in (0..rows).filter(|&row| top + usize::from(row) >= next) {
                let line = top + usize::from(row);
                let matches = query.row_matches(self.screen(), row);
                hits.extend(matches.into_iter().map(|m| Hit { line, col: m.start }));
            }
            next = top + usize::from(rows);
        }
        self.scroll_to(offset);
        hits
    }

    /// The screen at the bottom of the output, ignoring the scroll offset.
    pub fn live(&self) -> Cow<'_, vt100::Screen> {
        let screen = self.parser.screen();
        if screen.scrollback() == 0 {
            Cow::Borrowed(screen)
        } else {
            let mut live = screen.clone();
            live.set_scrollback(0);
            Cow::Owned(live)
        }
    }

    /// Last non-blank row of the live screen, trimmed. Ignores the scroll offset.
    pub fn last_line(&self) -> Option<String> {
        let screen = self.live();
        let (_, cols) = screen.size();
        screen
            .rows(0, cols.get())
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .last()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_line_is_last_non_blank_live_row() {
        let mut m = PaneMirror::new(Size { rows: 3, cols: 10 });
        assert_eq!(m.last_line(), None);
        m.apply(1, b"one\r\ntwo\r\nthree\r\nfour  ");
        assert!(matches!(m.live(), Cow::Borrowed(_)));
        m.scroll_to(1);
        assert_eq!(m.last_line().as_deref(), Some("four"));
        assert_eq!(m.live().contents(), "two\nthree\nfour  ");
        assert_eq!(m.scroll_offset(), 1);
        m.scroll_to(0);
        m.apply(2, b"\x1b[2J");
        assert_eq!(m.last_line(), None);
    }

    #[test]
    fn snapshot_then_ordered_output() {
        let mut m = PaneMirror::new(Size::DEFAULT);
        m.reset(Size { rows: 3, cols: 10 }, 5, b"snap");
        m.apply(5, b"-stale"); // already contained in the snapshot
        m.apply(6, b"-new");
        assert_eq!(m.screen().contents(), "snap-new");
        assert_eq!(m.screen().size().0.get(), 3);
    }

    /// A 3-row mirror holding lines `1..=lines`.
    fn numbered(lines: usize) -> (PaneMirror, Vec<u8>) {
        let size = Size { rows: 3, cols: 10 };
        let data: Vec<u8> = (1..=lines)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("\r\n")
            .into_bytes();
        let mut m = PaneMirror::new(size);
        m.reset(size, 1, &data);
        (m, data)
    }

    #[test]
    fn scrolling_is_clamped_to_history() {
        let (mut m, _) = numbered(10);
        assert_eq!(m.scrollback_len(), 7);
        assert_eq!(m.scroll_offset(), 0);

        m.scroll_by(2);
        assert_eq!(m.scroll_offset(), 2);
        assert_eq!(m.screen().contents(), "6\n7\n8");

        m.scroll_by(100);
        assert_eq!(m.scroll_offset(), 7);
        m.scroll_by(-100);
        assert_eq!(m.scroll_offset(), 0);

        m.scroll_to(usize::MAX);
        assert_eq!(m.scroll_offset(), 7);
    }

    #[test]
    fn reset_keeps_the_scroll_offset() {
        let (mut m, data) = numbered(10);
        m.scroll_to(5);
        m.reset(Size { rows: 3, cols: 20 }, 2, &data);
        assert_eq!(m.scroll_offset(), 5);

        // Less history than before: clamped.
        m.reset(Size { rows: 3, cols: 20 }, 3, b"1\r\n2\r\n3\r\n4");
        assert_eq!(m.scroll_offset(), 1);
    }

    #[test]
    fn find_searches_the_whole_history_once() {
        // 8 lines on 3 rows: the last page overlaps the one before it.
        let (mut m, data) = numbered(8);
        m.apply(1, &data);
        m.apply(2, b" x\r\n1 x");
        m.scroll_to(2);
        let query = Query::new("x").unwrap();
        let hit = |line, col| Hit { line, col };
        assert_eq!(m.find(&query), [hit(7, 2), hit(8, 2)]);
        assert_eq!(m.scroll_offset(), 2);
        let query = Query::new("1").unwrap();
        assert_eq!(m.find(&query), [hit(0, 0), hit(8, 0)]);
    }
}
