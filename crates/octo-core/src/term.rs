//! The terminal emulator behind each pane (ADR 0002).
//!
//! Wraps `vt100` so the rest of the crate never touches it directly, which
//! keeps a later switch of emulator contained to this module.

use std::num::NonZeroU16;

use octo_protocol::Size;

/// Rows of scrollback kept on the server, replayed in snapshots so clients
/// get their history back after attaching, resizing or resyncing.
const SERVER_SCROLLBACK: usize = 2000;

/// Signals produced while processing a chunk of output.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TermSignals {
    /// Bytes to write back to the PTY (answers to terminal queries).
    pub responses: Vec<u8>,
    pub bell: bool,
    /// Set when the program changed its window title.
    pub title: Option<String>,
}

#[derive(Default)]
struct Callbacks {
    signals: TermSignals,
}

impl vt100::Callbacks for Callbacks {
    fn audible_bell(&mut self, _: &mut vt100::Screen) {
        self.signals.bell = true;
    }

    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.signals.title = Some(String::from_utf8_lossy(title).into_owned());
    }

    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        _i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let first = params.first().and_then(|p| p.first()).copied();
        let reply: Option<String> = match (i1, c, first) {
            // DSR: device status.
            (None, 'n', Some(5)) => Some("\x1b[0n".into()),
            // DSR: cursor position report (1-based).
            (None, 'n', Some(6)) => {
                let (row, col) = screen.cursor_position();
                Some(format!("\x1b[{};{}R", row + 1, col + 1))
            }
            // DA1: primary device attributes (VT100 with advanced video).
            (None, 'c', None | Some(0)) => Some("\x1b[?1;2c".into()),
            // DA2: secondary device attributes.
            (Some(b'>'), 'c', None | Some(0)) => Some("\x1b[>0;0;0c".into()),
            _ => None,
        };
        if let Some(reply) = reply {
            self.signals.responses.extend_from_slice(reply.as_bytes());
        }
    }

    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        // OSC 10/11 color queries: answer with a neutral dark theme so
        // programs that wait for a reply don't stall.
        match params {
            [b"10", b"?"] => self
                .signals
                .responses
                .extend_from_slice(b"\x1b]10;rgb:d0d0/d0d0/d0d0\x1b\\"),
            [b"11", b"?"] => self
                .signals
                .responses
                .extend_from_slice(b"\x1b]11;rgb:0000/0000/0000\x1b\\"),
            _ => {}
        }
    }
}

fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v).unwrap_or(NonZeroU16::MIN)
}

/// Server-side terminal state for one pane.
pub struct Emulator {
    parser: vt100::Parser<Callbacks>,
}

impl Emulator {
    pub fn new(size: Size) -> Self {
        Emulator {
            parser: vt100::Parser::new_with_callbacks(
                nz(size.rows),
                nz(size.cols),
                SERVER_SCROLLBACK,
                Callbacks::default(),
            ),
        }
    }

    /// Feeds program output and returns what it signalled.
    pub fn process(&mut self, bytes: &[u8]) -> TermSignals {
        self.parser.process(bytes);
        std::mem::take(&mut self.parser.callbacks_mut().signals)
    }

    pub fn resize(&mut self, size: Size) {
        self.parser.set_size(nz(size.rows), nz(size.cols));
    }

    pub fn size(&self) -> Size {
        let (rows, cols) = self.parser.screen().size();
        Size {
            rows: rows.get(),
            cols: cols.get(),
        }
    }

    /// Whether a full-screen program has the terminal.
    pub fn alternate_screen(&self) -> bool {
        self.parser.screen().alternate_screen()
    }

    /// Whether the program asked for pasted text to be marked as such.
    pub fn bracketed_paste(&self) -> bool {
        self.parser.screen().bracketed_paste()
    }

    /// Escape codes that, fed to a fresh parser, reproduce the scrollback,
    /// the visible screen and input modes.
    pub fn snapshot(&self) -> Vec<u8> {
        let screen = self.parser.screen();
        let mut data = history_formatted(screen);
        // `state_formatted` draws the screen but doesn't say which one it is.
        if screen.alternate_screen() {
            data.extend_from_slice(b"\x1b[?1049h");
        }
        data.extend_from_slice(screen.state_formatted().as_bytes());
        data
    }

    /// The visible screen as plain text, trailing blank rows trimmed. With
    /// `scrollback`, the history comes first (oldest row first).
    pub fn text(&self, scrollback: bool) -> String {
        let screen = self.parser.screen();
        let (_, cols) = screen.size();
        let mut lines: Vec<String> = Vec::new();
        if scrollback {
            // vt100 only exposes history through the view, so scroll a copy.
            let mut view = screen.clone();
            for offset in (1..=screen.scrollback_len()).rev() {
                view.set_scrollback(offset);
                lines.push(view.rows(0, cols.get()).next().unwrap_or_default());
            }
        }
        lines.extend(screen.rows(0, cols.get()));
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }
}

/// Escape codes that fill a fresh parser's scrollback with `screen`'s history,
/// oldest row first. Empty if there is no history.
fn history_formatted(screen: &vt100::Screen) -> Vec<u8> {
    let len = screen.scrollback_len();
    let mut out = Vec::new();
    if len == 0 {
        return out;
    }
    let (rows, cols) = screen.size();
    // vt100 only exposes history through the view, so scroll a copy.
    let mut view = screen.clone();
    for offset in (1..=len).rev() {
        view.set_scrollback(offset);
        if let Some(row) = view.rows_formatted(0, cols.get()).next() {
            out.extend_from_slice(row.as_bytes());
        }
        out.extend_from_slice(b"\x1b[m\r\n");
    }
    // The newest rows are still on screen: scroll them into history too.
    let on_screen = len.min(usize::from(rows.get() - 1));
    out.extend_from_slice(format!("\x1b[{rows};1H").as_bytes());
    out.resize(out.len() + on_screen, b'\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_cursor_position_query() {
        let mut e = Emulator::new(Size { rows: 5, cols: 20 });
        let s = e.process(b"ab\r\ncd\x1b[6n");
        assert_eq!(s.responses, b"\x1b[2;3R");
    }

    #[test]
    fn answers_device_attributes() {
        let mut e = Emulator::new(Size::DEFAULT);
        assert_eq!(e.process(b"\x1b[c").responses, b"\x1b[?1;2c");
        assert_eq!(e.process(b"\x1b[>c").responses, b"\x1b[>0;0;0c");
        assert_eq!(e.process(b"\x1b[5n").responses, b"\x1b[0n");
    }

    #[test]
    fn reports_bell_and_title() {
        let mut e = Emulator::new(Size::DEFAULT);
        let s = e.process(b"\x1b]2;hello\x07\x07");
        assert!(s.bell);
        assert_eq!(s.title.as_deref(), Some("hello"));
        // Signals are drained after each call.
        assert_eq!(e.process(b"x"), TermSignals::default());
    }

    #[test]
    fn capture_text_trims_blank_rows_and_adds_history() {
        let mut e = Emulator::new(Size { rows: 3, cols: 10 });
        e.process(b"one\r\ntwo\r\nthree\r\nfour");
        assert_eq!(e.text(false), "two\nthree\nfour");
        assert_eq!(e.text(true), "one\ntwo\nthree\nfour");
        let blank = Emulator::new(Size { rows: 3, cols: 10 });
        assert_eq!(blank.text(true), "");
    }

    #[test]
    fn snapshot_reproduces_the_screen() {
        let mut e = Emulator::new(Size { rows: 4, cols: 10 });
        e.process(b"\x1b[31mred\x1b[0m\r\nplain");
        let mut copy = vt100::Parser::new(nz(4), nz(10), 0);
        copy.process(&e.snapshot());
        assert_eq!(copy.screen().contents(), e.parser.screen().contents());
        assert_eq!(
            copy.screen().cell(0, 0).map(|c| c.fgcolor()),
            Some(vt100::Color::Idx(1))
        );
    }

    #[test]
    fn snapshot_keeps_the_alternate_screen() {
        let mut e = Emulator::new(Size { rows: 3, cols: 10 });
        e.process(b"main\x1b[?1049h\x1b[Hfull");
        let mut copy = vt100::Parser::new(nz(3), nz(10), SERVER_SCROLLBACK);
        copy.process(&e.snapshot());
        assert!(copy.screen().alternate_screen());
        assert_eq!(copy.screen().contents(), "full");
        // Scrolling a full-screen program leaves no history behind.
        copy.process(b"\x1b[3;1H\n\n");
        assert_eq!(copy.screen().scrollback_len(), 0);
    }

    /// Every history row (oldest first) with the color of its first cell.
    fn history(screen: &vt100::Screen) -> Vec<(String, Option<vt100::Color>)> {
        let mut view = screen.clone();
        (1..=screen.scrollback_len())
            .rev()
            .map(|offset| {
                view.set_scrollback(offset);
                let text = view.rows(0, view.size().1.get()).next();
                (
                    text.unwrap_or_default(),
                    view.cell(0, 0).map(|c| c.fgcolor()),
                )
            })
            .collect()
    }

    fn assert_snapshot_replays_history(lines: usize) {
        let mut e = Emulator::new(Size { rows: 4, cols: 10 });
        for i in 1..=lines {
            let end = if i == lines { "" } else { "\r\n" };
            e.process(format!("\x1b[3{}mline {i}\x1b[m{end}", i % 7 + 1).as_bytes());
        }
        let mut copy = vt100::Parser::new(nz(4), nz(10), SERVER_SCROLLBACK);
        copy.process(&e.snapshot());
        let original = e.parser.screen();
        assert_eq!(copy.screen().scrollback_len(), original.scrollback_len());
        assert_eq!(history(copy.screen()), history(original));
        assert_eq!(copy.screen().contents(), original.contents());
        assert_eq!(copy.screen().cursor_position(), original.cursor_position());
    }

    #[test]
    fn snapshot_replays_long_history() {
        assert_snapshot_replays_history(50);
    }

    #[test]
    fn snapshot_replays_history_shorter_than_the_screen() {
        // 5 lines on 4 rows leaves a single row of history.
        assert_snapshot_replays_history(5);
        assert_snapshot_replays_history(6);
    }

    #[test]
    fn snapshot_without_history_is_just_the_screen() {
        for lines in [0, 2] {
            assert_snapshot_replays_history(lines);
        }
        let e = Emulator::new(Size { rows: 4, cols: 10 });
        assert!(history_formatted(e.parser.screen()).is_empty());
    }
}
