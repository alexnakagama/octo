//! One pane: a child process on a PTY, its terminal state and agent state.
//!
//! Threads per pane:
//! - reader: PTY output → emulator → events. Owns the child and reports exit.
//! - writer: input queue → PTY. Writes can block when the program isn't
//!   reading; keeping them on their own thread means callers never block.

use std::collections::{BTreeSet, VecDeque};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use octo_protocol::{
    Activity, ActivityKind, AgentState, PaneId, PaneInfo, Size, TodoItem, TodoProgress, TodoStatus,
};
use portable_pty::{Child, ChildKiller, MasterPty, PtySize};
use tokio::sync::broadcast;

use crate::agent::AgentTracker;
use crate::engine::{EngineEvent, MAX_ACTIVITY_CHARS, Snapshot};
use crate::pace::Pace;
use crate::prompt::codex_approval;
use crate::sync::lock;
use crate::term::{Emulator, StyledLine};
use crate::usage::UsageReader;
use crate::worktree::Worktree;

/// Max queued input chunks per pane before input is dropped.
pub(crate) const INPUT_QUEUE: usize = 1024;

/// Pause between pasting a queued prompt and submitting it, so the program
/// doesn't take the Enter as part of the paste.
const ENTER_DELAY: Duration = Duration::from_millis(250);

/// How long a submitted prompt may take to start a turn before the queue
/// stops waiting for it. A slash command such as `/clear` starts none.
const TURN_START_TIMEOUT: Duration = Duration::from_secs(5);

/// Shortest time between two scans of a screen for an approval dialog.
const SCAN_INTERVAL: Duration = Duration::from_millis(100);

pub(crate) struct PaneState {
    pub emulator: Emulator,
    /// Sequence number of the last event affecting the screen.
    pub seq: u64,
    pub tracker: AgentTracker,
    pub info: PaneInfo,
    /// Counts pushes and changes of `info.pr`, so that the answer to a status
    /// query started before one is dropped.
    pub pr_generation: u64,
    /// Agent profile the pane was spawned from.
    pub profile: String,
    /// Command the spawn request asked for; empty means the profile's own.
    pub requested_command: Vec<String>,
    /// The agent's own conversation id, as last reported by a hook.
    pub agent_session: Option<String>,
    /// The transcript of that conversation, as last named by a hook.
    pub transcript: Option<PathBuf>,
    /// Paths the worktree has changed, as last measured.
    pub changed_files: Arc<BTreeSet<String>>,
    /// The agent's todo list; `info.todos` is its summary.
    pub todos: Vec<TodoItem>,
    /// Prompts waiting for the agent's turn to end, oldest first;
    /// `info.queued` mirrors it.
    pub queue: VecDeque<String>,
    /// When to submit the prompt that was just pasted.
    pub enter_at: Option<Instant>,
    /// Set after a delivery until the agent is seen working, so that each
    /// turn takes one prompt.
    pub awaiting_turn: bool,
    /// When a delivery that started no turn stops holding the queue; `None`
    /// while the hold comes from a key typed at a permission prompt.
    pub turn_deadline: Option<Instant>,
    /// The approval dialog on the screen, for an agent that reports none
    /// (ADR 0048).
    pub screen_prompt: Option<Activity>,
    /// The pane runs Codex, the one agent whose dialogs are known.
    pub scan_prompts: bool,
    /// The screen has changed since it was last scanned.
    pub unscanned: bool,
    pub scanned_at: Option<Instant>,
    /// Id of the menu last answered with [`Engine::choose`](crate::Engine::choose),
    /// and when.
    pub chosen: Option<(String, Instant)>,
}

/// Summary of a todo list; `None` if it is empty.
pub(crate) fn progress(items: &[TodoItem]) -> Option<TodoProgress> {
    if items.is_empty() {
        return None;
    }
    let count = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    let done = items.iter().filter(|i| i.status == TodoStatus::Completed);
    Some(TodoProgress {
        done: count(done.count()),
        total: count(items.len()),
        current: items
            .iter()
            .find(|i| i.status == TodoStatus::InProgress)
            .map(|i| i.text.clone()),
    })
}

/// Announces the pane's current `info`. Call it while still holding the lock
/// that `st` was changed under: sent after unlocking, an older `info` could
/// arrive last and leave clients with a stale one.
pub(crate) fn publish(events: &broadcast::Sender<EngineEvent>, st: &PaneState) {
    let _ = events.send(EngineEvent::PaneUpdated(st.info.clone()));
}

impl PaneState {
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            pane: self.info.id,
            seq: self.seq,
            size: self.emulator.size(),
            data: self.emulator.snapshot().into(),
        }
    }

    pub fn capture(&self, scrollback: bool) -> String {
        self.emulator.text(scrollback)
    }

    pub fn styled(&self, max: usize) -> Vec<StyledLine> {
        self.emulator.styled(max)
    }

    /// Re-evaluates the agent state; returns updated info if it changed.
    pub fn refresh(&mut self, now: Instant) -> Option<PaneInfo> {
        let prompted = self.scan_prompt(now);
        let state = self.tracker.evaluate(now);
        if let Some(state) = state {
            self.info.state = state;
            self.info.state_since = octo_protocol::now_ms();
            if state == AgentState::Working {
                self.awaiting_turn = false;
                self.turn_deadline = None;
            }
            if matches!(state, AgentState::Exited { .. }) {
                self.screen_prompt = None;
                self.unscanned = false;
            }
        } else if !prompted {
            return None;
        }
        self.info.activity = self.screen_prompt.clone();
        Some(self.info.clone())
    }

    /// Looks for an approval dialog if the screen changed and a scan is due.
    /// Returns whether the dialog appeared, changed or went away.
    fn scan_prompt(&mut self, now: Instant) -> bool {
        let due = self
            .scanned_at
            .is_none_or(|at| now.saturating_duration_since(at) >= SCAN_INTERVAL);
        if !self.unscanned || !due || !self.scan_prompts {
            return false;
        }
        self.unscanned = false;
        self.scanned_at = Some(now);
        let prompt = codex_approval(&self.emulator.text(false)).map(|text| Activity {
            kind: ActivityKind::Permission,
            text: text.chars().take(MAX_ACTIVITY_CHARS).collect(),
        });
        let changed = self.screen_prompt != prompt;
        self.screen_prompt = prompt;
        changed
    }

    /// Moves the queue along. Returns the bytes to write to the PTY, if any,
    /// and whether `info` changed.
    pub fn deliver(&mut self, now: Instant) -> (Option<Vec<u8>>, bool) {
        if matches!(self.info.state, AgentState::Exited { .. }) {
            self.enter_at = None;
            let dropped = !self.queue.is_empty();
            self.queue.clear();
            self.info.queued.clear();
            return (None, dropped);
        }
        if let Some(at) = self.enter_at {
            if at > now {
                return (None, false);
            }
            self.enter_at = None;
            self.turn_deadline = Some(now + TURN_START_TIMEOUT);
            return (Some(b"\r".to_vec()), false);
        }
        if self.turn_deadline.is_some_and(|at| at <= now) {
            self.awaiting_turn = false;
            self.turn_deadline = None;
        }
        let turn_over = matches!(self.info.state, AgentState::Waiting | AgentState::Idle);
        let permission = self
            .info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::Permission);
        // Without bracketed paste each line would be submitted on its own.
        if !turn_over || permission || self.awaiting_turn || !self.emulator.bracketed_paste() {
            return (None, false);
        }
        let Some(text) = self.queue.pop_front() else {
            return (None, false);
        };
        self.info.queued = self.queue.iter().cloned().collect();
        self.enter_at = Some(now + ENTER_DELAY);
        self.awaiting_turn = true;
        self.tracker.on_input(now);
        // An escape in the text could end the paste early.
        let paste = format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', ""));
        (Some(paste.into_bytes()), true)
    }
}

pub(crate) struct Pane {
    pub id: PaneId,
    pub state: Mutex<PaneState>,
    pub closed: AtomicBool,
    /// Set if the pane runs in a worktree created for it.
    pub worktree: Option<Worktree>,
    /// Where the agent's transcript has been read up to. Held while reading, so
    /// it is locked before `state`; under it, only with `try_lock`.
    pub usage: Mutex<UsageReader>,
    /// Never locked together with another lock.
    pub pace: Mutex<Pace>,
    /// Process id of the child, if the PTY library could tell.
    pub pid: Option<u32>,
    input: SyncSender<Vec<u8>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
}

pub(crate) struct PaneParts {
    pub state: PaneState,
    pub master: Box<dyn MasterPty + Send>,
    pub child: Box<dyn Child + Send + Sync>,
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    pub worktree: Option<Worktree>,
}

impl Pane {
    /// Builds the pane and starts its threads.
    pub fn start(
        parts: PaneParts,
        events: broadcast::Sender<EngineEvent>,
    ) -> std::io::Result<Arc<Pane>> {
        let (input, input_rx) = std::sync::mpsc::sync_channel(INPUT_QUEUE);
        let id = parts.state.info.id;
        let pane = Arc::new(Pane {
            id,
            state: Mutex::new(parts.state),
            closed: AtomicBool::new(false),
            worktree: parts.worktree,
            usage: Mutex::default(),
            pace: Mutex::default(),
            pid: parts.child.process_id(),
            input,
            killer: Mutex::new(parts.child.clone_killer()),
            master: Mutex::new(parts.master),
        });

        let writer = parts.writer;
        std::thread::Builder::new()
            .name(format!("octo-pane-{id}-write"))
            .spawn(move || write_loop(writer, input_rx))?;

        let reader_pane = Arc::clone(&pane);
        let (reader, child) = (parts.reader, parts.child);
        std::thread::Builder::new()
            .name(format!("octo-pane-{id}-read"))
            .spawn(move || read_loop(reader_pane, reader, child, events))?;

        Ok(pane)
    }

    /// Queues bytes for the PTY. Returns false if the queue is full.
    pub fn send_input(&self, data: Vec<u8>) -> bool {
        match self.input.try_send(data) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                tracing::warn!(pane = %self.id, "input queue full, dropping input");
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    pub fn resize_pty(&self, size: Size) {
        let pty_size = PtySize {
            rows: size.rows,
            cols: size.cols,
            pixel_width: 0,
            pixel_height: 0,
        };
        if let Err(e) = lock(&self.master).resize(pty_size) {
            tracing::warn!(pane = %self.id, "pty resize failed: {e}");
        }
    }

    pub fn kill(&self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Err(e) = lock(&self.killer).kill() {
            tracing::debug!(pane = %self.id, "kill: {e}");
        }
    }
}

fn write_loop(mut writer: Box<dyn Write + Send>, input: Receiver<Vec<u8>>) {
    for chunk in input {
        if writer
            .write_all(&chunk)
            .and_then(|()| writer.flush())
            .is_err()
        {
            break;
        }
    }
}

fn read_loop(
    pane: Arc<Pane>,
    mut reader: Box<dyn Read + Send>,
    mut child: Box<dyn Child + Send + Sync>,
    events: broadcast::Sender<EngineEvent>,
) {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            // EIO is how Linux reports that the child side closed.
            Err(_) => break,
        };
        let now = Instant::now();
        let data = &buf[..n];

        // Parse and publish under the pane lock so snapshots (taken under the
        // same lock) line up exactly with the output sequence (ADR 0002).
        let mut st = lock(&pane.state);
        let signals = st.emulator.process(data);
        st.seq += 1;
        st.unscanned = true;
        // In a shell pane, a full-screen program (an editor, a pager) redrawing
        // itself isn't work.
        if !(st.tracker.is_shell() && st.emulator.alternate_screen()) {
            st.tracker.on_output(now);
        }
        if signals.bell {
            st.tracker.on_bell();
        }
        let _ = events.send(EngineEvent::Output {
            pane: pane.id,
            seq: st.seq,
            data: data.into(),
        });
        let mut changed = st.refresh(now);
        if let Some(title) = signals.title {
            st.info.title = Some(title);
            changed = Some(st.info.clone());
        }
        if changed.is_some() && !pane.closed.load(Ordering::SeqCst) {
            publish(&events, &st);
        }
        drop(st);

        if !signals.responses.is_empty() {
            pane.send_input(signals.responses);
        }
    }

    let code = match child.wait() {
        Ok(status) => Some(status.exit_code()),
        Err(e) => {
            tracing::warn!(pane = %pane.id, "wait failed: {e}");
            None
        }
    };
    tracing::info!(pane = %pane.id, ?code, "process exited");
    let mut st = lock(&pane.state);
    st.tracker.on_exit(code);
    let now = Instant::now();
    let mut changed = st.refresh(now);
    // Drops the queue: nothing is left to deliver it to.
    if st.deliver(now).1 {
        changed = Some(st.info.clone());
    }
    st.todos.clear();
    let had_usage = st.info.usage.take().is_some();
    if st.info.todos.take().is_some() || had_usage || !st.info.subagents.is_empty() {
        st.info.subagents.clear();
        changed = Some(st.info.clone());
    }
    if changed.is_some() && !pane.closed.load(Ordering::SeqCst) {
        publish(&events, &st);
    }
}

#[cfg(test)]
mod tests {
    use octo_protocol::{Activity, HookEvent, WorkspaceId};

    use super::*;
    use crate::agent::Heuristics;

    /// An agent waiting at a prompt that accepts bracketed paste.
    fn waiting(prompts: &[&str]) -> (PaneState, Instant) {
        let now = Instant::now();
        let info = PaneInfo {
            id: PaneId(1),
            workspace: WorkspaceId(1),
            name: "a".into(),
            profile: "claude".into(),
            command: Vec::new(),
            cwd: None,
            state: AgentState::Starting,
            title: None,
            branch: None,
            changes: None,
            base: None,
            overlaps: Vec::new(),
            pr: None,
            pr_status: None,
            restored: false,
            state_since: 0,
            spawned_at: 0,
            activity: None,
            todos: None,
            subagents: Vec::new(),
            queued: prompts.iter().map(|p| (*p).into()).collect(),
            usage: None,
            touched: Vec::new(),
            changed_files: Vec::new(),
            issue: None,
            order: 0,
            pinned: false,
        };
        let mut st = PaneState {
            emulator: Emulator::new(Size::DEFAULT),
            seq: 0,
            tracker: AgentTracker::new(Heuristics::default()),
            queue: info.queued.iter().cloned().collect(),
            info,
            pr_generation: 0,
            profile: "claude".into(),
            requested_command: Vec::new(),
            agent_session: None,
            transcript: None,
            changed_files: Arc::default(),
            todos: Vec::new(),
            enter_at: None,
            awaiting_turn: false,
            turn_deadline: None,
            screen_prompt: None,
            scan_prompts: false,
            unscanned: false,
            scanned_at: None,
            chosen: None,
        };
        st.emulator.process(b"\x1b[?2004h");
        hook(&mut st, HookEvent::Waiting, now);
        (st, now)
    }

    fn hook(st: &mut PaneState, event: HookEvent, now: Instant) {
        st.tracker.on_hook(event);
        st.refresh(now);
    }

    fn paste(text: &str) -> Option<Vec<u8>> {
        Some(format!("\x1b[200~{text}\x1b[201~").into_bytes())
    }

    #[test]
    fn pastes_then_submits_after_a_delay() {
        let (mut st, now) = waiting(&["one\ntwo"]);
        assert_eq!(st.deliver(now), (paste("one\ntwo"), true));
        assert!(st.info.queued.is_empty());
        assert_eq!(st.deliver(now), (None, false));
        // The delay holds even if the agent's state moves in between.
        hook(&mut st, HookEvent::Working, now);
        assert_eq!(st.deliver(now + ENTER_DELAY), (Some(b"\r".to_vec()), false));
        assert_eq!(st.deliver(now + ENTER_DELAY), (None, false));
    }

    #[test]
    fn each_turn_takes_one_prompt() {
        let (mut st, now) = waiting(&["one", "two"]);
        assert_eq!(st.deliver(now), (paste("one"), true));
        let later = now + ENTER_DELAY;
        st.refresh(later);
        assert!(st.deliver(later).0.is_some());
        assert_eq!(st.deliver(later), (None, false));
        hook(&mut st, HookEvent::Working, later);
        assert_eq!(st.deliver(later), (None, false));
        hook(&mut st, HookEvent::Waiting, later);
        assert_eq!(st.deliver(later), (paste("two"), true));
    }

    #[test]
    fn a_prompt_that_starts_no_turn_holds_the_queue_only_for_a_while() {
        let (mut st, now) = waiting(&["/clear", "two"]);
        assert_eq!(st.deliver(now), (paste("/clear"), true));
        let entered = now + ENTER_DELAY;
        assert!(st.deliver(entered).0.is_some());
        // No turn starts; the agent stays at its prompt.
        hook(&mut st, HookEvent::Idle, entered);
        assert_eq!(st.deliver(entered + TURN_START_TIMEOUT / 2), (None, false));
        let late = entered + TURN_START_TIMEOUT;
        assert_eq!(st.deliver(late), (paste("two"), true));
    }

    #[test]
    fn the_hold_after_a_permission_key_does_not_time_out() {
        let (mut st, now) = waiting(&["one"]);
        st.awaiting_turn = true;
        st.turn_deadline = None;
        let much_later = now + 100 * TURN_START_TIMEOUT;
        assert_eq!(st.deliver(much_later), (None, false));
    }

    #[test]
    fn holds_at_a_permission_prompt_and_without_bracketed_paste() {
        let (mut st, now) = waiting(&["one"]);
        st.info.activity = Some(Activity {
            kind: ActivityKind::Permission,
            text: "needs permission".into(),
        });
        assert_eq!(st.deliver(now), (None, false));
        st.info.activity = None;
        st.emulator.process(b"\x1b[?2004l");
        assert_eq!(st.deliver(now), (None, false));
        assert_eq!(st.info.queued, ["one"]);
    }

    #[test]
    fn escapes_cannot_end_the_paste() {
        let (mut st, now) = waiting(&["a\x1b[201~b"]);
        assert_eq!(st.deliver(now).0, paste("a[201~b"));
    }

    #[test]
    fn exit_drops_the_queue() {
        let (mut st, now) = waiting(&["one"]);
        st.tracker.on_exit(Some(0));
        st.refresh(now);
        assert_eq!(st.deliver(now), (None, true));
        assert!(st.queue.is_empty() && st.info.queued.is_empty());
    }

    /// Prints to a pane's screen, as the reader thread does.
    fn print(st: &mut PaneState, data: &str, now: Instant) -> Option<PaneInfo> {
        st.emulator.process(data.replace('\n', "\r\n").as_bytes());
        st.unscanned = true;
        st.refresh(now)
    }

    fn dialog() -> String {
        format!(
            "\x1b[2J\x1b[H{}",
            include_str!("../tests/fixtures/codex/exec.txt")
        )
    }

    #[test]
    fn an_approval_dialog_is_reported_and_holds_the_queue() {
        let (mut st, now) = waiting(&["one"]);
        st.scan_prompts = true;
        let info = print(&mut st, &dialog(), now).unwrap();
        let activity = info.activity.unwrap();
        assert_eq!(activity.kind, ActivityKind::Permission);
        assert_eq!(activity.text, "curl -sS https://example.com -o page.html");

        // A state change keeps it.
        hook(&mut st, HookEvent::Idle, now);
        assert!(st.info.activity.is_some());
        assert_eq!(st.deliver(now), (None, false));

        let later = now + SCAN_INTERVAL;
        let info = print(&mut st, "\x1b[2J\x1b[Hdone", later).unwrap();
        assert_eq!(info.activity, None);
        assert_eq!(st.deliver(later), (paste("one"), true));
    }

    #[test]
    fn the_hooks_review_holds_the_queue() {
        let (mut st, now) = waiting(&["one"]);
        st.scan_prompts = true;
        let review = format!(
            "\x1b[2J\x1b[H{}",
            include_str!("../tests/fixtures/codex/hooks_review.txt")
        );
        let info = print(&mut st, &review, now).unwrap();
        let activity = info.activity.unwrap();
        assert_eq!(activity.kind, ActivityKind::Permission);
        assert_eq!(activity.text, "Hooks need review");
        assert_eq!(st.deliver(now), (None, false));
    }

    #[test]
    fn a_scan_that_comes_too_soon_is_made_later() {
        let (mut st, now) = waiting(&[]);
        st.scan_prompts = true;
        st.tracker.on_hook(HookEvent::Waiting);
        st.refresh(now);
        print(&mut st, "working", now);
        assert_eq!(print(&mut st, &dialog(), now), None);
        let info = st.refresh(now + SCAN_INTERVAL).unwrap();
        assert!(info.activity.is_some());
    }

    #[test]
    fn other_agents_screens_are_not_scanned() {
        let (mut st, now) = waiting(&[]);
        assert_eq!(print(&mut st, &dialog(), now), None);
        assert_eq!(st.info.activity, None);
    }
}
