//! One pane: a child process on a PTY, its terminal state and agent state.
//!
//! Threads per pane:
//! - reader: PTY output → emulator → events. Owns the child and reports exit.
//! - writer: input queue → PTY. Writes can block when the program isn't
//!   reading; keeping them on their own thread means callers never block.

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use octo_protocol::{PaneId, PaneInfo, Size, TodoItem, TodoProgress, TodoStatus};
use portable_pty::{Child, ChildKiller, MasterPty, PtySize};
use tokio::sync::broadcast;

use crate::agent::AgentTracker;
use crate::engine::{EngineEvent, Snapshot};
use crate::sync::lock;
use crate::term::Emulator;
use crate::worktree::Worktree;

/// Max queued input chunks per pane before input is dropped.
pub(crate) const INPUT_QUEUE: usize = 1024;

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
    /// Paths the worktree has changed, as last measured.
    pub changed_files: Arc<BTreeSet<String>>,
    /// The agent's todo list; `info.todos` is its summary.
    pub todos: Vec<TodoItem>,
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

    /// Re-evaluates the agent state; returns updated info if it changed.
    pub fn refresh(&mut self, now: Instant) -> Option<PaneInfo> {
        let state = self.tracker.evaluate(now)?;
        self.info.state = state;
        self.info.state_since = octo_protocol::now_ms();
        self.info.activity = None;
        Some(self.info.clone())
    }
}

pub(crate) struct Pane {
    pub id: PaneId,
    pub state: Mutex<PaneState>,
    pub closed: AtomicBool,
    /// Set if the pane runs in a worktree created for it.
    pub worktree: Option<Worktree>,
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
        drop(st);

        if let Some(info) = changed
            && !pane.closed.load(Ordering::SeqCst)
        {
            let _ = events.send(EngineEvent::PaneUpdated(info));
        }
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
    let mut changed = st.refresh(Instant::now());
    st.todos.clear();
    if st.info.todos.take().is_some() || !st.info.subagents.is_empty() {
        st.info.subagents.clear();
        changed = Some(st.info.clone());
    }
    drop(st);
    if let Some(info) = changed
        && !pane.closed.load(Ordering::SeqCst)
    {
        let _ = events.send(EngineEvent::PaneUpdated(info));
    }
}
