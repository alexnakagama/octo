//! The matching logic behind `ClientMsg::Wait`, kept free of I/O so it can be
//! tested on its own.

use octo_protocol::{AgentState, WaitFor};

/// What a [`Waiter`] decided after seeing a state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Keep waiting.
    Pending,
    /// The pane is in one of the target states.
    Reached,
    /// The pane exited and `exited` was not a target: it will never change.
    Exited,
}

pub(crate) struct Waiter {
    until: Vec<WaitFor>,
    initial: AgentState,
    need_change: bool,
    changed: bool,
}

impl Waiter {
    pub(crate) fn new(until: Vec<WaitFor>, change: bool, initial: AgentState) -> Self {
        Self {
            until,
            initial,
            need_change: change,
            changed: false,
        }
    }

    /// Feed the pane's current state; call it first with the initial state.
    pub(crate) fn observe(&mut self, state: &AgentState) -> Outcome {
        if *state != self.initial {
            self.changed = true;
        }
        let ready = !self.need_change || self.changed;
        if ready && self.until.iter().any(|w| w.matches(state)) {
            Outcome::Reached
        } else if state.is_exited() && !self.until.contains(&WaitFor::Exited) {
            Outcome::Exited
        } else {
            Outcome::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXITED: AgentState = AgentState::Exited { code: Some(0) };

    #[test]
    fn reaches_target_at_once_without_change() {
        let mut w = Waiter::new(vec![WaitFor::Waiting], false, AgentState::Waiting);
        assert_eq!(w.observe(&AgentState::Waiting), Outcome::Reached);
    }

    #[test]
    fn change_requires_leaving_the_initial_state() {
        let mut w = Waiter::new(vec![WaitFor::Waiting], true, AgentState::Waiting);
        assert_eq!(w.observe(&AgentState::Waiting), Outcome::Pending);
        assert_eq!(w.observe(&AgentState::Working), Outcome::Pending);
        assert_eq!(w.observe(&AgentState::Waiting), Outcome::Reached);
    }

    #[test]
    fn any_of_the_targets_counts() {
        let mut w = Waiter::new(
            vec![WaitFor::Waiting, WaitFor::Idle],
            false,
            AgentState::Working,
        );
        assert_eq!(w.observe(&AgentState::Working), Outcome::Pending);
        assert_eq!(w.observe(&AgentState::Idle), Outcome::Reached);
    }

    #[test]
    fn exit_without_target_is_reported() {
        let mut w = Waiter::new(vec![WaitFor::Idle], false, AgentState::Working);
        assert_eq!(w.observe(&EXITED), Outcome::Exited);
    }

    #[test]
    fn exit_as_target_is_reached() {
        let mut w = Waiter::new(vec![WaitFor::Exited], false, AgentState::Working);
        assert_eq!(w.observe(&EXITED), Outcome::Reached);
    }
}
