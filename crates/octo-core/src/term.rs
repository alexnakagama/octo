//! The terminal emulator behind each pane (ADR 0002).
//!
//! Wraps `vt100` so the rest of the crate never touches it directly, which
//! keeps a later switch of emulator contained to this module.

use std::num::NonZeroU16;

use octo_protocol::Size;

/// Rows of scrollback kept on the server. Clients keep their own; the server
/// only needs the visible screen for snapshots and query answers.
const SERVER_SCROLLBACK: usize = 0;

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

    /// Escape codes that reproduce the visible screen and input modes.
    pub fn snapshot(&self) -> Vec<u8> {
        self.parser.screen().state_formatted().into_bytes()
    }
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
}
