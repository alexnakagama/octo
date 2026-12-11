//! One client connection.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use octo_core::{CoreError, Engine, EngineEvent, Snapshot};
use octo_protocol::{
    ClientKind, ClientMsg, FrameError, PROTOCOL_VERSION, PaneId, ServerMsg, read_msg, write_msg,
};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, mpsc};

pub(crate) async fn serve(
    engine: Engine,
    stream: UnixStream,
    shutdown: Arc<Notify>,
    attached: Arc<AtomicUsize>,
) -> Result<(), FrameError> {
    let (mut rd, mut wr) = stream.into_split();

    let kind = match read_msg::<_, ClientMsg>(&mut rd).await? {
        Some(ClientMsg::Hello {
            protocol_version,
            kind,
        }) if protocol_version == PROTOCOL_VERSION => kind,
        Some(ClientMsg::Hello {
            protocol_version, ..
        }) => {
            let message = format!(
                "protocol mismatch: client v{protocol_version}, server v{PROTOCOL_VERSION}. \
                 Restart the server with `octo kill-server`."
            );
            return write_msg(&mut wr, &ServerMsg::Error { message }).await;
        }
        Some(_) => {
            let message = "expected Hello as the first message".to_owned();
            return write_msg(&mut wr, &ServerMsg::Error { message }).await;
        }
        None => return Ok(()),
    };

    match kind {
        ClientKind::Control => {
            write_msg(&mut wr, &welcome(&engine)).await?;
            while let Some(msg) = read_msg::<_, ClientMsg>(&mut rd).await? {
                let reply = handle(&engine, msg, &shutdown);
                write_msg(&mut wr, &reply).await?;
            }
            Ok(())
        }
        ClientKind::Attach => {
            let _attached = AttachGuard::new(attached);
            // Reading is not cancel-safe, so it gets its own task (see read_msg).
            let (tx, rx) = mpsc::channel(256);
            let reader = tokio::spawn(async move {
                loop {
                    match read_msg::<_, ClientMsg>(&mut rd).await {
                        Ok(Some(msg)) => {
                            if tx.send(msg).await.is_err() {
                                break;
                            }
                        }
                        Ok(None) => break,
                        Err(e) => {
                            tracing::debug!("client read error: {e}");
                            break;
                        }
                    }
                }
            });
            let result = Attached::new(engine, wr, shutdown).run(rx).await;
            reader.abort();
            result
        }
    }
}

/// Counts an attached client for as long as it is alive.
struct AttachGuard(Arc<AtomicUsize>);

impl AttachGuard {
    fn new(count: Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        AttachGuard(count)
    }
}

impl Drop for AttachGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn welcome(engine: &Engine) -> ServerMsg {
    ServerMsg::Welcome {
        server_version: env!("CARGO_PKG_VERSION").to_owned(),
        panes: engine.panes(),
        profiles: engine.profiles(),
    }
}

/// Applies a client request. `ServerMsg::Ok` means "nothing to report".
fn handle(engine: &Engine, msg: ClientMsg, shutdown: &Notify) -> ServerMsg {
    let result = match msg {
        ClientMsg::Hello { .. } => Err("already greeted".to_owned()),
        ClientMsg::Spawn(req) => {
            return match engine.spawn(req) {
                Ok(pane) => ServerMsg::Spawned { pane },
                Err(e) => ServerMsg::Error {
                    message: e.to_string(),
                },
            };
        }
        ClientMsg::Input { pane, data } => engine.write(pane, data).map_err(|e| e.to_string()),
        ClientMsg::Resize { default, panes } => {
            engine.resize(default, &panes);
            Ok(())
        }
        ClientMsg::Close { pane } => {
            return match engine.close(pane) {
                Ok(Some(message)) => ServerMsg::Notice { message },
                Ok(None) => ServerMsg::Ok,
                Err(e) => ServerMsg::Error {
                    message: e.to_string(),
                },
            };
        }
        ClientMsg::Hook {
            pane,
            event,
            session,
        } => engine.hook(pane, event, session).map_err(|e| e.to_string()),
        ClientMsg::ListPanes => return ServerMsg::Panes(engine.panes()),
        ClientMsg::Diff { pane } => {
            return match engine.diff(pane) {
                Ok((text, truncated)) => ServerMsg::Diff {
                    pane,
                    text,
                    truncated,
                },
                Err(e) => ServerMsg::Error {
                    message: e.to_string(),
                },
            };
        }
        ClientMsg::Merge { pane } => return notice(engine.merge(pane)),
        ClientMsg::Discard { pane } => return notice(engine.discard(pane)),
        ClientMsg::Shutdown => {
            shutdown.notify_one();
            Ok(())
        }
    };
    match result {
        Ok(()) => ServerMsg::Ok,
        Err(message) => ServerMsg::Error { message },
    }
}

fn notice(result: Result<String, CoreError>) -> ServerMsg {
    match result {
        Ok(message) => ServerMsg::Notice { message },
        Err(e) => ServerMsg::Error {
            message: e.to_string(),
        },
    }
}

/// An interactive client: gets snapshots, then output in order (ADR 0002).
struct Attached {
    engine: Engine,
    wr: OwnedWriteHalf,
    shutdown: Arc<Notify>,
    /// Last sequence number sent per pane; older output is skipped.
    seqs: HashMap<PaneId, u64>,
}

impl Attached {
    fn new(engine: Engine, wr: OwnedWriteHalf, shutdown: Arc<Notify>) -> Self {
        Attached {
            engine,
            wr,
            shutdown,
            seqs: HashMap::new(),
        }
    }

    async fn run(mut self, mut requests: mpsc::Receiver<ClientMsg>) -> Result<(), FrameError> {
        // Subscribe first, then read state: nothing can fall in between.
        let mut events = self.engine.subscribe();
        let welcome = welcome(&self.engine);
        self.send(&welcome).await?;
        self.send_all_snapshots().await?;

        loop {
            tokio::select! {
                msg = requests.recv() => {
                    let Some(msg) = msg else { return Ok(()) };
                    let reply = handle(&self.engine, msg, &self.shutdown);
                    if reply != ServerMsg::Ok {
                        self.send(&reply).await?;
                    }
                }
                ev = events.recv() => match ev {
                    Ok(ev) => self.forward(ev).await?,
                    Err(RecvError::Lagged(n)) => {
                        tracing::debug!("client lagged by {n} events, resyncing");
                        self.send(&ServerMsg::Panes(self.engine.panes())).await?;
                        self.send_all_snapshots().await?;
                    }
                    Err(RecvError::Closed) => return Ok(()),
                },
            }
        }
    }

    async fn forward(&mut self, ev: EngineEvent) -> Result<(), FrameError> {
        match ev {
            EngineEvent::Output { pane, seq, data } => {
                if self.seqs.get(&pane).is_some_and(|&last| seq <= last) {
                    return Ok(());
                }
                self.seqs.insert(pane, seq);
                let msg = ServerMsg::Output {
                    pane,
                    seq,
                    data: data.to_vec(),
                };
                self.send(&msg).await
            }
            EngineEvent::Snapshot(snap) => self.send_snapshot(snap).await,
            EngineEvent::PaneAdded(info) => {
                let id = info.id;
                self.send(&ServerMsg::PaneAdded(info)).await?;
                if let Some(snap) = self.engine.snapshot(id) {
                    self.send_snapshot(snap).await?;
                }
                Ok(())
            }
            EngineEvent::PaneUpdated(info) => self.send(&ServerMsg::PaneUpdated(info)).await,
            EngineEvent::PaneRemoved(pane) => {
                self.seqs.remove(&pane);
                self.send(&ServerMsg::PaneRemoved { pane }).await
            }
        }
    }

    async fn send_all_snapshots(&mut self) -> Result<(), FrameError> {
        self.seqs.clear();
        for info in self.engine.panes() {
            if let Some(snap) = self.engine.snapshot(info.id) {
                self.send_snapshot(snap).await?;
            }
        }
        Ok(())
    }

    async fn send_snapshot(&mut self, snap: Snapshot) -> Result<(), FrameError> {
        self.seqs.insert(snap.pane, snap.seq);
        let msg = ServerMsg::Snapshot {
            pane: snap.pane,
            seq: snap.seq,
            size: snap.size,
            data: snap.data.to_vec(),
        };
        self.send(&msg).await
    }

    async fn send(&mut self, msg: &ServerMsg) -> Result<(), FrameError> {
        write_msg(&mut self.wr, msg).await
    }
}
