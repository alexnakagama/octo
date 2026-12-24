//! Decides when the main loop redraws, so output floods don't redraw more often
//! than a terminal can usefully show.

use std::time::{Duration, Instant};

/// A redraw asked for and not yet made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    Nothing,
    /// Waits until `min_gap` has passed since the last draw.
    Gapped,
    /// Doesn't wait.
    Now,
}

pub(crate) struct FrameGate {
    min_gap: Duration,
    last: Option<Instant>,
    pending: Pending,
}

impl FrameGate {
    /// The first frame is due at once.
    pub(crate) fn new(min_gap: Duration) -> Self {
        Self {
            min_gap,
            last: None,
            pending: Pending::Now,
        }
    }

    /// Asks for a draw as soon as the gap allows.
    pub(crate) fn request(&mut self) {
        if self.pending == Pending::Nothing {
            self.pending = Pending::Gapped;
        }
    }

    /// Asks for a draw on the next pass.
    pub(crate) fn request_now(&mut self) {
        self.pending = Pending::Now;
    }

    pub(crate) fn due(&self, now: Instant) -> bool {
        match self.pending {
            Pending::Nothing => false,
            Pending::Gapped => self.last.is_none_or(|last| now >= last + self.min_gap),
            Pending::Now => true,
        }
    }

    /// When to wake up for a draw that waits for the gap.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        match self.pending {
            Pending::Gapped => self.last.map(|last| last + self.min_gap),
            Pending::Nothing | Pending::Now => None,
        }
    }

    pub(crate) fn drawn(&mut self, now: Instant) {
        self.last = Some(now);
        self.pending = Pending::Nothing;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAP: Duration = Duration::from_millis(16);
    const SOON: Duration = Duration::from_millis(1);

    /// A gate that has just drawn, and when it did.
    fn drawn_gate() -> (FrameGate, Instant) {
        let start = Instant::now();
        let mut gate = FrameGate::new(GAP);
        gate.drawn(start);
        (gate, start)
    }

    #[test]
    fn first_draw_is_due() {
        assert!(FrameGate::new(GAP).due(Instant::now()));
    }

    #[test]
    fn output_inside_the_gap_waits_for_the_deadline() {
        let (mut gate, start) = drawn_gate();
        gate.request();
        assert!(!gate.due(start + SOON));
        assert_eq!(gate.deadline(), Some(start + GAP));
        assert!(gate.due(start + GAP));
    }

    #[test]
    fn request_now_beats_a_waiting_draw() {
        let (mut gate, start) = drawn_gate();
        gate.request();
        gate.request_now();
        assert!(gate.due(start + SOON));
        assert_eq!(gate.deadline(), None);
        // Later output doesn't push it back.
        gate.request();
        assert!(gate.due(start + SOON));
    }

    #[test]
    fn nothing_is_due_after_a_draw() {
        let (mut gate, start) = drawn_gate();
        gate.request();
        gate.drawn(start + GAP);
        assert!(!gate.due(start + GAP * 3));
        assert_eq!(gate.deadline(), None);
    }
}
