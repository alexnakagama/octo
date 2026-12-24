//! What the user sends to a pane: keys, answers to prompts and menus, and queued prompts.

use std::sync::MutexGuard;
use std::time::{Duration, Instant};

use octo_protocol::{ActivityKind, AgentState, PaneId};

use super::{CoreError, Engine, deliver};
use crate::pane::PaneState;
use crate::prompt::{self, Menu};
use crate::sync::lock;

/// How long a menu that was just answered is refused, so that a second tap
/// doesn't type into it before the agent has redrawn.
const CHOOSE_SETTLE: Duration = Duration::from_secs(1);

/// What answers a menu.
enum MenuAnswer<'a> {
    /// Esc.
    Cancel,
    /// The option numbered so.
    Choose(u8),
    /// Exactly the options numbered so, in a menu of checkboxes.
    Check(&'a [u8]),
}

impl Engine {
    /// Sends user input to a pane.
    pub fn write(&self, pane: PaneId, data: Vec<u8>) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        pane.send_input(data);
        let st = lock(&pane.state);
        self.after_input(st);
        Ok(())
    }

    /// Sends mouse input that answers nothing, so the pane's state stays.
    pub fn pointer(&self, pane: PaneId, data: Vec<u8>) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        lock(&pane.state).tracker.on_pointer(Instant::now());
        pane.send_input(data);
        Ok(())
    }

    /// The user looked at the pane: an agent that only finished its turn no
    /// longer waits. One that asks something still does.
    pub fn seen(&self, pane: PaneId) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let st = lock(&pane.state);
        let turn_done = st
            .info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::TurnDone);
        if st.info.state == AgentState::Waiting
            && turn_done
            && prompt::menu(&st.emulator.text(false)).is_none()
        {
            self.after_input(st);
        }
        Ok(())
    }

    /// Presses `key` (`1`, `2`, `3` or Esc) at the permission prompt that
    /// appeared at `since`, and sends nothing if the pane has moved on.
    pub fn answer_prompt(&self, pane: PaneId, since: u64, key: u8) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        if !matches!(key, b'1'..=b'3' | 0x1b) {
            return Err(CoreError::Queue("not an answer to a prompt"));
        }
        // Checked and sent under one lock, so a hook can't slip in between.
        let st = lock(&pane.state);
        if st.info.state_since != since {
            return Err(CoreError::Stale);
        }
        let permission = st
            .info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::Permission);
        if st.info.state != AgentState::Waiting || !permission {
            return Err(CoreError::Queue("there is no permission prompt"));
        }
        pane.send_input(vec![key]);
        self.after_input(st);
        Ok(())
    }

    /// Presses Esc to stop the turn an agent has been working on since `since`,
    /// and sends nothing if the pane has moved on or isn't working.
    pub fn interrupt(&self, pane: PaneId, since: u64) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        // Checked and sent under one lock, so a hook can't slip in between.
        let st = lock(&pane.state);
        if st.info.state_since != since {
            return Err(CoreError::Stale);
        }
        if st.tracker.is_shell() {
            return Err(CoreError::Queue("a shell has no turns"));
        }
        if st.info.state != AgentState::Working {
            return Err(CoreError::Queue("it is not working"));
        }
        pane.send_input(vec![0x1b]);
        self.after_input(st);
        Ok(())
    }

    /// The selection menu the pane is waiting at, read from its screen under
    /// the pane lock.
    pub fn menu(&self, pane: PaneId) -> Option<Menu> {
        let pane = self.pane(pane).ok()?;
        let st = lock(&pane.state);
        if !may_show_menu(st.info.state) {
            return None;
        }
        prompt::menu(&st.emulator.text(false))
    }

    /// Picks option `n` of the menu `menu`, or cancels it with Esc for `None`,
    /// and sends nothing if the pane no longer shows that menu.
    pub fn choose(&self, pane: PaneId, menu: &str, n: Option<u8>) -> Result<(), CoreError> {
        let answer = n.map_or(MenuAnswer::Cancel, MenuAnswer::Choose);
        self.answer_menu(pane, None, menu, answer)
    }

    /// Ticks exactly the options numbered in `picks` of the menu of checkboxes
    /// `menu`, then confirms them, and sends nothing if the pane no longer shows it.
    pub fn check(&self, pane: PaneId, menu: &str, picks: &[u8]) -> Result<(), CoreError> {
        self.answer_menu(pane, None, menu, MenuAnswer::Check(picks))
    }

    /// Like [`Engine::choose`], but only in the wait that began at `since`: the
    /// same options asked again later have the same id.
    pub fn choose_in_wait(
        &self,
        pane: PaneId,
        since: u64,
        menu: &str,
        n: u8,
    ) -> Result<(), CoreError> {
        self.answer_menu(pane, Some(since), menu, MenuAnswer::Choose(n))
    }

    fn answer_menu(
        &self,
        pane: PaneId,
        since: Option<u64>,
        menu: &str,
        answer: MenuAnswer<'_>,
    ) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        // Checked and sent under one lock, so output or a hook can't slip in between.
        let mut st = lock(&pane.state);
        if since.is_some_and(|since| st.info.state_since != since) {
            return Err(CoreError::Stale);
        }
        let answered = st
            .chosen
            .as_ref()
            .is_some_and(|(id, at)| id == menu && at.elapsed() < CHOOSE_SETTLE);
        let shown = (may_show_menu(st.info.state) && !answered)
            .then(|| prompt::menu(&st.emulator.text(false)))
            .flatten()
            .filter(|m| m.id == menu)
            .ok_or(CoreError::Stale)?;
        let at = |n: u8| {
            shown
                .options
                .iter()
                .position(|o| o.n == n)
                .ok_or(CoreError::Queue("no such option"))
        };
        let keys = match answer {
            MenuAnswer::Cancel => vec![0x1b],
            MenuAnswer::Choose(_) if shown.checks.is_some() => {
                return Err(CoreError::Queue("pick the options, then confirm"));
            }
            MenuAnswer::Choose(n) => menu_keys(&shown, at(n)?)?,
            MenuAnswer::Check(picks) => {
                let picks = picks
                    .iter()
                    .map(|&n| at(n))
                    .collect::<Result<Vec<_>, _>>()?;
                check_keys(&shown, &picks)?
            }
        };
        pane.send_input(keys);
        st.chosen = Some((shown.id, Instant::now()));
        self.after_input(st);
        Ok(())
    }

    /// Updates the pane's state after input was sent to it.
    fn after_input(&self, mut st: MutexGuard<'_, PaneState>) {
        let now = Instant::now();
        // The key that answers a permission prompt hides it from us; don't
        // let the queue type into what may still be on screen.
        if st
            .info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::Permission)
        {
            st.awaiting_turn = true;
            st.turn_deadline = None;
        }
        st.tracker.on_input(now);
        let changed = st.refresh(now);
        if changed.is_some() {
            self.publish(&st);
        }
    }

    /// Holds `text` until the agent's turn ends, then submits it. An agent
    /// that is already waiting for input gets it at once.
    pub fn queue(&self, pane: PaneId, text: String) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        if text.trim().is_empty() {
            return Err(CoreError::Queue("it is empty"));
        }
        let mut st = lock(&pane.state);
        if st.tracker.is_shell() {
            return Err(CoreError::Queue("a shell has no turns"));
        }
        if matches!(st.info.state, AgentState::Exited { .. }) {
            return Err(CoreError::Queue("the program has exited"));
        }
        st.queue.push_back(text);
        st.info.queued = st.queue.iter().cloned().collect();
        deliver(&pane, &mut st, Instant::now());
        self.publish(&st);
        Ok(())
    }

    /// Drops the prompts that haven't been delivered.
    pub fn clear_queue(&self, pane: PaneId) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let mut st = lock(&pane.state);
        // Also a way out of the hold after a permission prompt.
        st.awaiting_turn = false;
        st.turn_deadline = None;
        if st.queue.is_empty() {
            return Ok(());
        }
        st.queue.clear();
        st.info.queued.clear();
        self.publish(&st);
        Ok(())
    }
}

/// Whether a pane in `state` may be waiting at a menu. Answering one question
/// of several makes the pane idle, and no hook says that the next one is up.
fn may_show_menu(state: AgentState) -> bool {
    matches!(state, AgentState::Waiting | AgentState::Idle)
}

/// The keys that tick exactly the options at `picks` of a menu of checkboxes
/// and confirm them, in one write. Claude Code takes a run of characters in one
/// write as text, so each tick is a Space with arrow keys between them, never
/// a digit.
pub(super) fn check_keys(menu: &Menu, picks: &[usize]) -> Result<Vec<u8>, CoreError> {
    let Some(checks) = &menu.checks else {
        return Err(CoreError::Queue("not a menu of checkboxes"));
    };
    let mut keys = Vec::new();
    let mut cursor = menu.selected;
    let mut move_to = |keys: &mut Vec<u8>, to: usize| {
        let arrow: &[u8] = if to > cursor { b"\x1b[B" } else { b"\x1b[A" };
        keys.extend(arrow.repeat(to.abs_diff(cursor)));
        cursor = to;
    };
    for (at, option) in menu.options.iter().enumerate() {
        let want = picks.contains(&at);
        if want == checks.checked.get(at).copied().unwrap_or(false) {
            continue;
        }
        // Ticking it would open a text field instead.
        if want && prompt::asks_for_text(&option.label) {
            return Err(CoreError::Queue("that option needs typing at the computer"));
        }
        move_to(&mut keys, at);
        keys.push(b' ');
    }
    // The confirming row comes after the last option.
    move_to(&mut keys, menu.options.len());
    keys.push(b'\r');
    Ok(keys)
}

/// The keys that pick option `at` of `menu`: its digit, or for a menu without
/// numbers the arrow keys from the cursor to it, then Enter, in one write.
pub(super) fn menu_keys(menu: &Menu, at: usize) -> Result<Vec<u8>, CoreError> {
    if menu.numbered {
        return match menu.options[at].n {
            n @ 1..=9 => Ok(vec![b'0' + n]),
            _ => Err(CoreError::Queue("option out of reach")),
        };
    }
    let arrow: &[u8] = if at > menu.selected {
        b"\x1b[B"
    } else {
        b"\x1b[A"
    };
    let mut keys = arrow.repeat(at.abs_diff(menu.selected));
    keys.push(b'\r');
    Ok(keys)
}
