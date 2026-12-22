//! Agent state detection (ADR 0003): a pure state machine fed with signals
//! and timestamps.
//!
//! Priority: exit > hook events > heuristics. Once a pane has received any
//! hook event, hooks are authoritative for that pane and heuristics are off.
//! The exception is an agent that only reports the end of a turn (ADR 0047):
//! input after such a report puts the heuristics back in charge.

use std::time::{Duration, Instant};

use octo_protocol::{AgentState, HookEvent};

#[derive(Debug, Clone, Copy)]
pub struct Heuristics {
    /// Output within this window means the agent is working.
    pub active_window: Duration,
    /// Output this soon after user input is treated as echo, not work.
    pub echo_window: Duration,
}

impl Default for Heuristics {
    fn default() -> Self {
        Heuristics {
            active_window: Duration::from_millis(1500),
            echo_window: Duration::from_millis(300),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AgentTracker {
    heuristics: Heuristics,
    state: AgentState,
    exited: Option<Option<u32>>,
    hook: Option<HookEvent>,
    last_output: Option<Instant>,
    last_input: Option<Instant>,
    last_pointer: Option<Instant>,
    worked_since_input: bool,
    bell: bool,
    /// The pane runs a shell, not an agent: quiet output isn't a question.
    shell: bool,
    /// The agent's hooks don't say when a turn starts.
    turn_end_only: bool,
}

impl AgentTracker {
    pub fn new(heuristics: Heuristics) -> Self {
        AgentTracker {
            heuristics,
            state: AgentState::Starting,
            exited: None,
            hook: None,
            last_output: None,
            last_input: None,
            last_pointer: None,
            worked_since_input: false,
            bell: false,
            shell: false,
            turn_end_only: false,
        }
    }

    /// A tracker for a shell pane: going quiet means idle, not waiting.
    pub fn for_shell(heuristics: Heuristics) -> Self {
        AgentTracker {
            shell: true,
            ..Self::new(heuristics)
        }
    }

    /// A tracker for an agent whose hooks only report the end of a turn.
    pub fn for_turn_end_hooks(heuristics: Heuristics) -> Self {
        AgentTracker {
            turn_end_only: true,
            ..Self::new(heuristics)
        }
    }

    pub fn is_shell(&self) -> bool {
        self.shell
    }

    pub fn state(&self) -> AgentState {
        self.state
    }

    /// The user sent input to the pane.
    pub fn on_input(&mut self, now: Instant) {
        self.last_input = Some(now);
        self.worked_since_input = false;
        self.bell = false;
        // Answering a waiting agent acknowledges it.
        if self.hook == Some(HookEvent::Waiting) {
            if self.turn_end_only {
                // Nothing will say that the next turn started, so watch the
                // output again, ignoring what the last turn printed.
                self.hook = None;
                self.last_output = None;
            } else {
                self.hook = Some(HookEvent::Idle);
            }
        }
    }

    /// The mouse moved over the program. That answers nothing, but what the
    /// program redraws for it isn't work either.
    pub fn on_pointer(&mut self, now: Instant) {
        self.last_pointer = Some(now);
    }

    /// The program produced output.
    pub fn on_output(&mut self, now: Instant) {
        if let Some(input) = self.last_input
            && now.saturating_duration_since(input) < self.heuristics.echo_window
        {
            return;
        }
        // An agent already at work keeps working under a moving mouse.
        if !self.recently_active(now)
            && let Some(pointer) = self.last_pointer
            && now.saturating_duration_since(pointer) < self.heuristics.echo_window
        {
            return;
        }
        self.last_output = Some(now);
        self.worked_since_input = true;
    }

    /// The program rang the bell (usually: "I need you").
    pub fn on_bell(&mut self) {
        self.bell = true;
    }

    /// Returns whether the event says anything new: a reminder doesn't once
    /// the turn is known to be over.
    pub fn on_hook(&mut self, event: HookEvent) -> bool {
        self.hook = Some(match (event, self.hook) {
            (HookEvent::Reminder, Some(HookEvent::Waiting | HookEvent::Idle)) => return false,
            (HookEvent::Reminder, _) => HookEvent::Waiting,
            (event, _) => event,
        });
        true
    }

    pub fn on_exit(&mut self, code: Option<u32>) {
        self.exited = Some(code);
    }

    /// Recomputes the state. Returns the new state if it changed.
    pub fn evaluate(&mut self, now: Instant) -> Option<AgentState> {
        let next = self.compute(now);
        if next == self.state {
            None
        } else {
            self.state = next;
            Some(next)
        }
    }

    fn recently_active(&self, now: Instant) -> bool {
        self.last_output
            .is_some_and(|t| now.saturating_duration_since(t) < self.heuristics.active_window)
    }

    fn compute(&self, now: Instant) -> AgentState {
        if let Some(code) = self.exited {
            return AgentState::Exited { code };
        }
        if let Some(hook) = self.hook {
            return match hook {
                HookEvent::Working => AgentState::Working,
                HookEvent::Waiting | HookEvent::Reminder => AgentState::Waiting,
                HookEvent::Idle => AgentState::Idle,
            };
        }
        if self.bell {
            return AgentState::Waiting;
        }
        if self.recently_active(now) {
            AgentState::Working
        } else if self.worked_since_input && !self.shell {
            AgentState::Waiting
        } else if self.last_output.is_none() && self.last_input.is_none() {
            AgentState::Starting
        } else {
            AgentState::Idle
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn tracker() -> (AgentTracker, Instant) {
        (AgentTracker::new(Heuristics::default()), Instant::now())
    }

    #[test]
    fn starts_in_starting() {
        let (mut t, now) = tracker();
        assert_eq!(t.evaluate(now), None);
        assert_eq!(t.state(), AgentState::Starting);
    }

    #[test]
    fn output_means_working_then_waiting_when_quiet() {
        let (mut t, now) = tracker();
        t.on_output(now);
        assert_eq!(t.evaluate(now + 10 * MS), Some(AgentState::Working));
        assert_eq!(t.evaluate(now + 2000 * MS), Some(AgentState::Waiting));
    }

    #[test]
    fn input_acknowledges_waiting_and_echo_is_ignored() {
        let (mut t, now) = tracker();
        t.on_output(now);
        t.evaluate(now + 2000 * MS);
        assert_eq!(t.state(), AgentState::Waiting);

        let typed = now + 3000 * MS;
        t.on_input(typed);
        t.on_output(typed + 5 * MS); // echo of the keystroke
        assert_eq!(t.evaluate(typed + 10 * MS), Some(AgentState::Idle));
    }

    #[test]
    fn bell_means_waiting() {
        let (mut t, now) = tracker();
        t.on_bell();
        assert_eq!(t.evaluate(now), Some(AgentState::Waiting));
    }

    #[test]
    fn hooks_override_heuristics() {
        let (mut t, now) = tracker();
        t.on_hook(HookEvent::Working);
        // Long silence would heuristically mean waiting, but the hook says working.
        assert_eq!(t.evaluate(now + 60_000 * MS), Some(AgentState::Working));
        t.on_hook(HookEvent::Waiting);
        assert_eq!(t.evaluate(now), Some(AgentState::Waiting));
        t.on_input(now);
        assert_eq!(t.evaluate(now), Some(AgentState::Idle));
    }

    #[test]
    fn a_reminder_only_ends_a_turn_still_thought_to_run() {
        let (mut t, now) = tracker();
        t.on_hook(HookEvent::Waiting);
        t.on_input(now);
        assert!(!t.on_hook(HookEvent::Reminder));
        assert_eq!(t.evaluate(now), Some(AgentState::Idle));

        // Interrupting Claude Code sends no `Stop`.
        t.on_hook(HookEvent::Working);
        t.on_input(now);
        assert_eq!(t.evaluate(now), Some(AgentState::Working));
        assert!(t.on_hook(HookEvent::Reminder));
        assert_eq!(t.evaluate(now), Some(AgentState::Waiting));
    }

    #[test]
    fn the_pointer_answers_nothing() {
        let (mut t, now) = tracker();
        t.on_hook(HookEvent::Waiting);
        t.evaluate(now);
        t.on_pointer(now);
        assert_eq!(t.evaluate(now), None);
        assert_eq!(t.state(), AgentState::Waiting);
    }

    #[test]
    fn redrawing_under_the_pointer_is_not_work() {
        let (mut t, now) = tracker();
        t.on_input(now);
        t.evaluate(now);
        let moved = now + 5000 * MS;
        t.on_pointer(moved);
        t.on_output(moved + 5 * MS);
        assert_eq!(t.evaluate(moved + 10 * MS), None);
        assert_eq!(t.state(), AgentState::Idle);

        // Real work isn't hidden by a mouse that keeps moving.
        let work = moved + 1000 * MS;
        t.on_output(work);
        for n in 1..=20 {
            let at = work + n * 200 * MS;
            t.on_pointer(at);
            t.on_output(at + 5 * MS);
            t.evaluate(at + 10 * MS);
            assert_eq!(t.state(), AgentState::Working);
        }
    }

    #[test]
    fn turn_end_hooks_leave_the_next_turn_to_the_heuristics() {
        let now = Instant::now();
        let mut t = AgentTracker::for_turn_end_hooks(Heuristics::default());
        t.on_output(now);
        t.on_hook(HookEvent::Waiting);
        assert_eq!(t.evaluate(now + 60_000 * MS), Some(AgentState::Waiting));

        // The last turn's output is recent, but it isn't work on this input.
        let typed = now + 100 * MS;
        t.on_input(typed);
        assert_eq!(t.evaluate(typed), Some(AgentState::Idle));

        t.on_output(typed + 400 * MS);
        assert_eq!(t.evaluate(typed + 410 * MS), Some(AgentState::Working));
        t.on_hook(HookEvent::Waiting);
        assert_eq!(t.evaluate(typed + 420 * MS), Some(AgentState::Waiting));
    }

    #[test]
    fn quiet_shell_is_idle_but_a_bell_still_means_waiting() {
        let now = Instant::now();
        let mut t = AgentTracker::for_shell(Heuristics::default());
        t.on_output(now);
        assert_eq!(t.evaluate(now + 10 * MS), Some(AgentState::Working));
        assert_eq!(t.evaluate(now + 2000 * MS), Some(AgentState::Idle));
        t.on_bell();
        assert_eq!(t.evaluate(now + 2000 * MS), Some(AgentState::Waiting));
    }

    #[test]
    fn exit_wins() {
        let (mut t, now) = tracker();
        t.on_hook(HookEvent::Working);
        t.on_exit(Some(0));
        assert_eq!(t.evaluate(now), Some(AgentState::Exited { code: Some(0) }));
    }
}
