use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use octo_protocol::{ENV_PANE_ID, ENV_SOCKET, HookEvent, PaneId, PaneInfo, Size, SpawnRequest};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use tokio::sync::broadcast;

use crate::agent::{AgentTracker, Heuristics};
use crate::pane::{Pane, PaneParts, PaneState};
use crate::profile;
use crate::sync::lock;
use crate::term::Emulator;

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Exported to panes as `OCTO_SOCKET` so `octo hook` can reach the daemon.
    pub socket_path: Option<PathBuf>,
    /// Capacity of the event broadcast. Subscribers that fall further behind
    /// get `Lagged` and must resync from snapshots.
    pub event_capacity: usize,
    pub heuristics: Heuristics,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            socket_path: None,
            event_capacity: 4096,
            heuristics: Heuristics::default(),
        }
    }
}

/// Full screen state of a pane at `seq`.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub pane: PaneId,
    pub seq: u64,
    pub size: Size,
    pub data: Arc<[u8]>,
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    Output {
        pane: PaneId,
        seq: u64,
        data: Arc<[u8]>,
    },
    /// The screen was reset (e.g. after a resize); replaces the mirror.
    Snapshot(Snapshot),
    PaneAdded(PaneInfo),
    PaneUpdated(PaneInfo),
    PaneRemoved(PaneId),
}

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("unknown agent profile `{0}`")]
    UnknownProfile(String),
    #[error("no command to run")]
    EmptyCommand,
    #[error("no such pane: {0}")]
    NoSuchPane(PaneId),
    #[error("pty error: {0}")]
    Pty(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// The session engine. Cheap to clone; all clones share state.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

struct Inner {
    config: EngineConfig,
    panes: Mutex<BTreeMap<PaneId, Arc<Pane>>>,
    next_id: AtomicU32,
    size: Mutex<Size>,
    events: broadcast::Sender<EngineEvent>,
}

impl Engine {
    pub fn new(config: EngineConfig) -> Self {
        let (events, _) = broadcast::channel(config.event_capacity.max(16));
        Engine {
            inner: Arc::new(Inner {
                config,
                panes: Mutex::new(BTreeMap::new()),
                next_id: AtomicU32::new(1),
                size: Mutex::new(Size::DEFAULT),
                events,
            }),
        }
    }

    /// Subscribe before reading state (panes, snapshots) so no event is missed.
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.inner.events.subscribe()
    }

    pub fn profiles(&self) -> Vec<String> {
        profile::builtin().into_iter().map(|p| p.name).collect()
    }

    pub fn panes(&self) -> Vec<PaneInfo> {
        self.pane_list()
            .iter()
            .map(|p| lock(&p.state).info.clone())
            .collect()
    }

    pub fn snapshot(&self, pane: PaneId) -> Option<Snapshot> {
        let pane = self.pane(pane).ok()?;
        let st = lock(&pane.state);
        Some(st.snapshot())
    }

    pub fn spawn(&self, req: SpawnRequest) -> Result<PaneId, CoreError> {
        let command = if req.command.is_empty() {
            profile::resolve(&req.profile)
                .ok_or_else(|| CoreError::UnknownProfile(req.profile.clone()))?
                .command
        } else {
            req.command.clone()
        };
        let (program, args) = command.split_first().ok_or(CoreError::EmptyCommand)?;

        let id = PaneId(self.inner.next_id.fetch_add(1, Ordering::SeqCst));
        let size = *lock(&self.inner.size);

        let pty = native_pty_system()
            .openpty(PtySize {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| CoreError::Pty(e.to_string()))?;

        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        if let Some(cwd) = &req.cwd {
            cmd.cwd(cwd);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env(ENV_PANE_ID, id.to_string());
        if let Some(socket) = &self.inner.config.socket_path {
            cmd.env(ENV_SOCKET, socket);
        }
        for (k, v) in &req.env {
            cmd.env(k, v);
        }

        let child = pty
            .slave
            .spawn_command(cmd)
            .map_err(|e| CoreError::Pty(format!("failed to start `{program}`: {e}")))?;
        // Drop our copy of the slave so reads see EOF when the child exits.
        drop(pty.slave);
        let reader = pty
            .master
            .try_clone_reader()
            .map_err(|e| CoreError::Pty(e.to_string()))?;
        let writer = pty
            .master
            .take_writer()
            .map_err(|e| CoreError::Pty(e.to_string()))?;

        let info = PaneInfo {
            id,
            name: req.name.clone().unwrap_or_else(|| req.profile.clone()),
            command: command.clone(),
            cwd: req.cwd.clone(),
            state: octo_protocol::AgentState::Starting,
            title: None,
        };
        let state = PaneState {
            emulator: Emulator::new(size),
            seq: 0,
            tracker: AgentTracker::new(self.inner.config.heuristics),
            info: info.clone(),
        };

        // Register and announce before the reader starts, so PaneAdded
        // always precedes the pane's first Output.
        let mut panes = lock(&self.inner.panes);
        let _ = self.inner.events.send(EngineEvent::PaneAdded(info));
        let pane = Pane::start(
            PaneParts {
                state,
                master: pty.master,
                child,
                reader,
                writer,
            },
            self.inner.events.clone(),
        )?;
        panes.insert(id, pane);
        drop(panes);

        tracing::info!(pane = %id, ?command, "spawned");
        Ok(id)
    }

    /// Sends user input to a pane.
    pub fn write(&self, pane: PaneId, data: Vec<u8>) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        pane.send_input(data);
        let now = Instant::now();
        let mut st = lock(&pane.state);
        st.tracker.on_input(now);
        let changed = st.refresh(now);
        drop(st);
        if let Some(info) = changed {
            let _ = self.inner.events.send(EngineEvent::PaneUpdated(info));
        }
        Ok(())
    }

    /// Resizes every pane. Each resized pane emits a fresh snapshot.
    pub fn resize(&self, size: Size) {
        let size = Size::clamped(size.rows, size.cols);
        {
            let mut current = lock(&self.inner.size);
            if *current == size {
                return;
            }
            *current = size;
        }
        for pane in self.pane_list() {
            pane.resize_pty(size);
            let mut st = lock(&pane.state);
            st.emulator.resize(size);
            st.seq += 1;
            let _ = self.inner.events.send(EngineEvent::Snapshot(st.snapshot()));
        }
    }

    pub fn size(&self) -> Size {
        *lock(&self.inner.size)
    }

    /// Kills the pane's process (if running) and removes the pane.
    pub fn close(&self, pane: PaneId) -> Result<(), CoreError> {
        let removed = lock(&self.inner.panes)
            .remove(&pane)
            .ok_or(CoreError::NoSuchPane(pane))?;
        removed.kill();
        let _ = self.inner.events.send(EngineEvent::PaneRemoved(pane));
        tracing::info!(%pane, "closed");
        Ok(())
    }

    pub fn hook(&self, pane: PaneId, event: HookEvent) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let mut st = lock(&pane.state);
        st.tracker.on_hook(event);
        let changed = st.refresh(Instant::now());
        drop(st);
        if let Some(info) = changed {
            let _ = self.inner.events.send(EngineEvent::PaneUpdated(info));
        }
        Ok(())
    }

    /// Re-evaluates time-based agent state. Call periodically (e.g. 4×/s).
    pub fn tick(&self, now: Instant) {
        for pane in self.pane_list() {
            let changed = lock(&pane.state).refresh(now);
            if let Some(info) = changed {
                let _ = self.inner.events.send(EngineEvent::PaneUpdated(info));
            }
        }
    }

    /// Closes every pane.
    pub fn shutdown(&self) {
        let ids: Vec<PaneId> = lock(&self.inner.panes).keys().copied().collect();
        for id in ids {
            let _ = self.close(id);
        }
    }

    fn pane(&self, id: PaneId) -> Result<Arc<Pane>, CoreError> {
        lock(&self.inner.panes)
            .get(&id)
            .cloned()
            .ok_or(CoreError::NoSuchPane(id))
    }

    fn pane_list(&self) -> Vec<Arc<Pane>> {
        lock(&self.inner.panes).values().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use octo_protocol::AgentState;

    use super::*;

    fn sh(script: &str) -> SpawnRequest {
        SpawnRequest {
            command: vec!["sh".into(), "-c".into(), script.into()],
            ..SpawnRequest::profile("test")
        }
    }

    /// Collects events until `pred` matches or the timeout passes.
    fn wait_for(
        rx: &mut broadcast::Receiver<EngineEvent>,
        mut pred: impl FnMut(&EngineEvent) -> bool,
    ) -> Vec<EngineEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut seen = Vec::new();
        while Instant::now() < deadline {
            match rx.try_recv() {
                Ok(ev) => {
                    let done = pred(&ev);
                    seen.push(ev);
                    if done {
                        return seen;
                    }
                }
                Err(broadcast::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("event stream error: {e}"),
            }
        }
        panic!("timed out; saw {seen:?}");
    }

    fn output_text(events: &[EngineEvent], pane: PaneId) -> String {
        let mut s = String::new();
        for ev in events {
            if let EngineEvent::Output { pane: p, data, .. } = ev
                && *p == pane
            {
                s.push_str(&String::from_utf8_lossy(data));
            }
        }
        s
    }

    #[test]
    fn spawns_and_reports_output_and_exit() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine.spawn(sh("printf hello; exit 3")).unwrap();
        let events = wait_for(
            &mut rx,
            |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
        );
        assert!(matches!(events[0], EngineEvent::PaneAdded(ref i) if i.id == id));
        assert!(output_text(&events, id).contains("hello"));
        assert_eq!(
            engine.panes()[0].state,
            AgentState::Exited { code: Some(3) }
        );
    }

    #[test]
    fn input_reaches_the_process_and_snapshot_shows_it() {
        let engine = Engine::new(EngineConfig::default());
        let mut rx = engine.subscribe();
        let id = engine
            .spawn(sh("read line; echo got:$line; sleep 5"))
            .unwrap();
        engine.write(id, b"abc\r".to_vec()).unwrap();
        let mut text = String::new();
        wait_for(&mut rx, |ev| {
            if let EngineEvent::Output { data, .. } = ev {
                text.push_str(&String::from_utf8_lossy(data));
            }
            text.contains("got:abc")
        });
        let snap = engine.snapshot(id).unwrap();
        assert!(String::from_utf8_lossy(&snap.data).contains("got:abc"));
        assert!(snap.seq > 0);
        engine.close(id).unwrap();
        assert!(engine.panes().is_empty());
    }

    #[test]
    fn resize_emits_snapshot_with_new_size() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        let mut rx = engine.subscribe();
        let size = Size {
            rows: 40,
            cols: 100,
        };
        engine.resize(size);
        let events = wait_for(&mut rx, |ev| matches!(ev, EngineEvent::Snapshot(_)));
        let Some(EngineEvent::Snapshot(snap)) = events.last() else {
            unreachable!()
        };
        assert_eq!((snap.pane, snap.size), (id, size));
        engine.shutdown();
    }

    #[test]
    fn hooks_drive_state() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine.spawn(sh("sleep 5")).unwrap();
        engine.hook(id, HookEvent::Waiting).unwrap();
        assert_eq!(engine.panes()[0].state, AgentState::Waiting);
        engine.shutdown();
    }

    #[test]
    fn unknown_profile_is_an_error() {
        let engine = Engine::new(EngineConfig::default());
        let err = engine.spawn(SpawnRequest::profile("nope")).unwrap_err();
        assert!(matches!(err, CoreError::UnknownProfile(_)));
    }
}
