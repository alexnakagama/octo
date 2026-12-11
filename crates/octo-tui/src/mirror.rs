//! Client-side copy of a pane's screen, rebuilt from snapshots and output
//! (ADR 0002).

use std::num::NonZeroU16;

use octo_protocol::Size;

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
    pub fn reset(&mut self, size: Size, seq: u64, data: &[u8]) {
        *self = PaneMirror::new(size);
        self.parser.process(data);
        self.seq = seq;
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_then_ordered_output() {
        let mut m = PaneMirror::new(Size::DEFAULT);
        m.reset(Size { rows: 3, cols: 10 }, 5, b"snap");
        m.apply(5, b"-stale"); // already contained in the snapshot
        m.apply(6, b"-new");
        assert_eq!(m.screen().contents(), "snap-new");
        assert_eq!(m.screen().size().0.get(), 3);
    }
}
