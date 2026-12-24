//! One client connection.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use octo_core::{CoreError, Engine, EngineEvent, Snapshot};
use octo_protocol::{
    AwayDigest, ClientKind, ClientMsg, FrameError, PROTOCOL_VERSION, PaneId, ServerMsg, WaitFor,
    now_ms, read_msg, write_msg,
};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, mpsc, oneshot, watch};

use crate::away::AwayLog;
use crate::wait::{Outcome, Waiter};
use crate::web::{WebHandle, WebOp, lock};

/// Who is attached, and what happened while nobody was.
#[derive(Clone, Default)]
pub(crate) struct Presence {
    pub(crate) count: Arc<AtomicUsize>,
    /// The count only changes under this lock, so that starting and taking the
    /// log can't happen out of order.
    pub(crate) log: Arc<Mutex<AwayLog>>,
}

pub(crate) async fn serve(
    engine: Engine,
    stream: UnixStream,
    shutdown: Arc<Notify>,
    presence: Presence,
    updates: watch::Receiver<Option<String>>,
    web: WebHandle,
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
            write_msg(&mut wr, &welcome(&engine, None)).await?;
            while let Some(msg) = read_msg::<_, ClientMsg>(&mut rd).await? {
                let reply = match msg {
                    ClientMsg::Wait {
                        pane,
                        until,
                        change,
                    } => wait(&engine, pane, until, change).await,
                    msg @ (ClientMsg::SetWeb { .. }
                    | ClientMsg::WebPair { .. }
                    | ClientMsg::WebCancelPair
                    | ClientMsg::WebRevoke { .. }) => {
                        // Always some: the pattern above is the same set.
                        let Some(op) = WebOp::from_msg(&msg) else {
                            continue;
                        };
                        match web.request(op).await {
                            Some(status) => ServerMsg::Web(status),
                            None => ServerMsg::Error {
                                message: "server shutting down".to_owned(),
                            },
                        }
                    }
                    msg if waits_on_network(&msg) => {
                        let (tx, rx) = oneshot::channel();
                        let started = off_connection(&engine, msg, |reply| {
                            // Fails only if this connection is gone.
                            let _ = tx.send(reply);
                        });
                        match started {
                            Ok(()) => rx.await.unwrap_or_else(|_| ServerMsg::Error {
                                message: "the request to GitHub failed".to_owned(),
                            }),
                            Err(e) => no_thread(&e),
                        }
                    }
                    msg if runs_git(&msg) || reads_transcript(&msg) => {
                        on_blocking_thread(&engine, msg, &shutdown).await
                    }
                    msg => handle(&engine, msg, &shutdown),
                };
                write_msg(&mut wr, &reply).await?;
            }
            Ok(())
        }
        ClientKind::Attach => {
            let (_attached, away) = AttachGuard::new(presence, engine.clone());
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
            let result = Attached::new(engine, wr, shutdown, updates, web)
                .run(rx, away)
                .await;
            reader.abort();
            result
        }
    }
}

/// Counts an attached client for as long as it is alive.
struct AttachGuard {
    presence: Presence,
    engine: Engine,
}

impl AttachGuard {
    /// Also returns the digest, if this is the only client attached.
    fn new(presence: Presence, engine: Engine) -> (Self, Option<AwayDigest>) {
        let away = {
            let mut log = lock(&presence.log);
            if presence.count.fetch_add(1, Ordering::Relaxed) == 0 {
                log.take(now_ms(), &engine.panes())
            } else {
                None
            }
        };
        (AttachGuard { presence, engine }, away)
    }
}

impl Drop for AttachGuard {
    fn drop(&mut self) {
        let mut log = lock(&self.presence.log);
        if self.presence.count.fetch_sub(1, Ordering::Relaxed) == 1 {
            log.start(now_ms(), &self.engine.panes());
        }
    }
}

fn welcome(engine: &Engine, away: Option<AwayDigest>) -> ServerMsg {
    ServerMsg::Welcome {
        server_version: env!("CARGO_PKG_VERSION").to_owned(),
        panes: engine.panes(),
        workspaces: engine.workspaces(),
        profiles: engine.profiles(),
        away,
    }
}

/// Usage is only for display, so a transcript that can't be read must not
/// fail the agent's hook.
fn read_usage(engine: &Engine, pane: PaneId, transcript: Option<String>) {
    let Some(path) = transcript else { return };
    if let Err(e) = engine.transcript(pane, Path::new(&path)) {
        tracing::debug!("reading token usage for pane {pane}: {e}");
    }
}

/// Applies a client request. Blocks for those that [`runs_git`] names.
/// `ServerMsg::Ok` means "nothing to report".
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
        ClientMsg::Pointer { pane, data } => engine.pointer(pane, data).map_err(|e| e.to_string()),
        ClientMsg::Seen { pane } => engine.seen(pane).map_err(|e| e.to_string()),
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
        ClientMsg::Restart { pane, fresh } => {
            engine.restart(pane, fresh).map_err(|e| e.to_string())
        }
        ClientMsg::Hook {
            pane,
            event,
            session,
            activity,
            todo,
            subagent,
            transcript,
            file,
        } => event
            .map_or(Ok(()), |event| engine.hook(pane, event, session, activity))
            // After `hook`, which clears the usage and the list of an earlier
            // conversation.
            .map(|()| read_usage(engine, pane, transcript))
            .and_then(|()| todo.map_or(Ok(()), |op| engine.todo(pane, op)))
            .and_then(|()| subagent.map_or(Ok(()), |op| engine.subagent(pane, op)))
            .and_then(|()| file.map_or(Ok(()), |path| engine.touch(pane, &path)))
            .map_err(|e| e.to_string()),
        ClientMsg::ContextWindow { pane, window, used } => engine
            .context_window(pane, window, used)
            .map_err(|e| e.to_string()),
        ClientMsg::ListPanes => return ServerMsg::Panes(engine.panes()),
        ClientMsg::Queue { pane, text } => engine.queue(pane, text).map_err(|e| e.to_string()),
        ClientMsg::ClearQueue { pane } => engine.clear_queue(pane).map_err(|e| e.to_string()),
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
        ClientMsg::Wait { .. } => Err("wait needs a control connection".to_owned()),
        ClientMsg::Capture { pane, scrollback } => {
            return match engine.capture(pane, scrollback) {
                Some(text) => ServerMsg::Captured { pane, text },
                None => ServerMsg::Error {
                    message: format!("no such pane: {pane}"),
                },
            };
        }
        ClientMsg::Merge { pane } => {
            return match engine.merge(pane) {
                Err(CoreError::Conflict { files }) => ServerMsg::MergeConflict { pane, files },
                result => notice(result),
            };
        }
        ClientMsg::Discard { pane } => return notice(engine.discard(pane)),
        ClientMsg::OpenPr { .. }
        | ClientMsg::PrFeedback { .. }
        | ClientMsg::CleanUpPr { .. }
        | ClientMsg::ListIssues { .. }
        | ClientMsg::RepoInfo { .. }
        | ClientMsg::GithubInfo { .. }
        | ClientMsg::CatchUp { .. } => Err(OFF_CONNECTION.to_owned()),
        ClientMsg::Update { pane } => {
            return match engine.update(pane) {
                Err(CoreError::Conflict { files }) => ServerMsg::UpdateConflict { pane, files },
                result => notice(result),
            };
        }
        ClientMsg::CreateWorkspace { name, cwd } => {
            return ServerMsg::WorkspaceCreated {
                workspace: engine.create_workspace(name, cwd),
            };
        }
        ClientMsg::RenameWorkspace { workspace, name } => engine
            .rename_workspace(workspace, name)
            .map_err(|e| e.to_string()),
        ClientMsg::RenamePane { pane, name } => {
            engine.rename_pane(pane, name).map_err(|e| e.to_string())
        }
        ClientMsg::PinPane { pane, pinned } => {
            engine.pin_pane(pane, pinned).map_err(|e| e.to_string())
        }
        ClientMsg::MovePane { pane, to } => engine.move_pane(pane, to).map_err(|e| e.to_string()),
        ClientMsg::MoveWorkspace { workspace, to } => engine
            .move_workspace(workspace, to)
            .map_err(|e| e.to_string()),
        ClientMsg::CloseWorkspace { workspace } => {
            engine.close_workspace(workspace).map_err(|e| e.to_string())
        }
        // Answered by the daemon's main loop, not here.
        ClientMsg::SetWeb { .. }
        | ClientMsg::WebPair { .. }
        | ClientMsg::WebCancelPair
        | ClientMsg::WebRevoke { .. } => Err(OFF_CONNECTION.to_owned()),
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

/// Blocks until `pane` reaches one of `until`. Subscribes before reading the
/// pane's state, so no change can slip in between. Server shutdown closes
/// every pane, which ends the wait with an error.
async fn wait(engine: &Engine, pane: PaneId, until: Vec<WaitFor>, change: bool) -> ServerMsg {
    let mut events = engine.subscribe();
    let find = |engine: &Engine| engine.panes().into_iter().find(|p| p.id == pane);
    let Some(initial) = find(engine) else {
        return ServerMsg::Error {
            message: format!("no such pane: {pane}"),
        };
    };
    let mut waiter = Waiter::new(until, change, initial.state);
    let mut info = initial;
    loop {
        match waiter.observe(&info.state) {
            Outcome::Reached | Outcome::Exited => return ServerMsg::Waited(info),
            Outcome::Pending => {}
        }
        loop {
            match events.recv().await {
                Ok(EngineEvent::PaneUpdated(i)) if i.id == pane => {
                    info = i;
                    break;
                }
                Ok(EngineEvent::PaneRemoved(p)) if p == pane => {
                    return ServerMsg::Error {
                        message: "pane closed while waiting".to_owned(),
                    };
                }
                Ok(_) => {}
                Err(RecvError::Lagged(_)) => match find(engine) {
                    Some(i) => {
                        info = i;
                        break;
                    }
                    None => {
                        return ServerMsg::Error {
                            message: "pane closed while waiting".to_owned(),
                        };
                    }
                },
                Err(RecvError::Closed) => {
                    return ServerMsg::Error {
                        message: "server shutting down".to_owned(),
                    };
                }
            }
        }
    }
}

const OFF_CONNECTION: &str = "this request is answered off the connection";

/// True for the requests that [`off_connection`] answers.
fn waits_on_network(msg: &ClientMsg) -> bool {
    match msg {
        ClientMsg::OpenPr { .. }
        | ClientMsg::PrFeedback { .. }
        | ClientMsg::CleanUpPr { .. }
        | ClientMsg::ListIssues { .. }
        // git can be slow too, in a large repository.
        | ClientMsg::RepoInfo { .. }
        | ClientMsg::GithubInfo { .. }
        // A transcript can take a while to read and parse.
        | ClientMsg::CatchUp { .. } => true,
        ClientMsg::Spawn(req) => req.issue.is_some(),
        _ => false,
    }
}

/// True for the requests that run git on this machine, which can be slow in a
/// large repository or with hooks. Spawns without a worktree don't, but clients
/// match the answers to their spawns by order, so all of them count.
fn runs_git(msg: &ClientMsg) -> bool {
    matches!(
        msg,
        ClientMsg::Spawn(_)
            | ClientMsg::Restart { .. }
            | ClientMsg::Close { .. }
            | ClientMsg::CloseWorkspace { .. }
            | ClientMsg::Diff { .. }
            | ClientMsg::Merge { .. }
            | ClientMsg::Update { .. }
            | ClientMsg::Discard { .. }
    )
}

/// True for the agents' reports, which can read a transcript or wait for
/// another report that does. They only come over control connections.
fn reads_transcript(msg: &ClientMsg) -> bool {
    matches!(
        msg,
        ClientMsg::Hook { .. } | ClientMsg::ContextWindow { .. }
    )
}

/// [`handle`]s a request without stalling a tokio worker. Unlike with
/// [`off_connection`], daemon shutdown waits for it, so that a merge isn't
/// left half done.
async fn on_blocking_thread(engine: &Engine, msg: ClientMsg, shutdown: &Arc<Notify>) -> ServerMsg {
    let (engine, shutdown) = (engine.clone(), Arc::clone(shutdown));
    tokio::task::spawn_blocking(move || handle(&engine, msg, &shutdown))
        .await
        .unwrap_or_else(|e| ServerMsg::Error {
            message: format!("the request failed: {e}"),
        })
}

/// Answers `jobs` through `late`, one at a time and in order. Finishes those
/// already asked for when the client detaches.
async fn run_git_jobs(
    engine: Engine,
    shutdown: Arc<Notify>,
    mut jobs: mpsc::UnboundedReceiver<ClientMsg>,
    late: mpsc::Sender<ServerMsg>,
) {
    while let Some(msg) = jobs.recv().await {
        let reply = on_blocking_thread(&engine, msg, &shutdown).await;
        if reply != ServerMsg::Ok {
            // Fails only if the connection is gone.
            let _ = late.send(reply).await;
        }
    }
}

/// Answers a request on a thread of its own: it waits on the network, on git
/// or on a large file, which must stall neither the client nor a tokio worker. Unlike `spawn_blocking`,
/// the thread does not hold up daemon shutdown.
fn off_connection(
    engine: &Engine,
    msg: ClientMsg,
    reply: impl FnOnce(ServerMsg) + Send + 'static,
) -> std::io::Result<()> {
    let engine = engine.clone();
    std::thread::Builder::new()
        .name("github".to_owned())
        .spawn(move || reply(ask_github(&engine, msg)))?;
    Ok(())
}

fn ask_github(engine: &Engine, msg: ClientMsg) -> ServerMsg {
    match msg {
        ClientMsg::OpenPr { pane, title } => notice(engine.open_pr(pane, title.as_deref())),
        ClientMsg::PrFeedback { pane } => match engine.pr_feedback(pane) {
            Ok(feedback) => ServerMsg::PrFeedback { pane, feedback },
            Err(e) => ServerMsg::Error {
                message: e.to_string(),
            },
        },
        ClientMsg::CleanUpPr { pane } => notice(engine.clean_up_pr(pane)),
        ClientMsg::ListIssues { cwd } => match engine.list_issues(cwd.as_deref()) {
            Ok(issues) => ServerMsg::Issues { issues },
            Err(e) => ServerMsg::Error {
                message: e.to_string(),
            },
        },
        ClientMsg::RepoInfo { cwd } => {
            let info = engine.repo_info(&cwd);
            ServerMsg::RepoInfo { cwd, info }
        }
        ClientMsg::GithubInfo { cwd } => {
            let status = engine.github_status(&cwd);
            ServerMsg::GithubInfo { cwd, status }
        }
        ClientMsg::CatchUp { pane } => match engine.catch_up(pane) {
            Ok(catch_up) => ServerMsg::CatchUp { pane, catch_up },
            Err(e) => ServerMsg::Error {
                message: e.to_string(),
            },
        },
        ClientMsg::Spawn(req) => match engine.spawn(req) {
            Ok(pane) => ServerMsg::Spawned { pane },
            Err(e) => ServerMsg::Error {
                message: e.to_string(),
            },
        },
        _ => ServerMsg::Error {
            message: OFF_CONNECTION.to_owned(),
        },
    }
}

fn no_thread(e: &std::io::Error) -> ServerMsg {
    ServerMsg::Error {
        message: format!("cannot start the request: {e}"),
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
    /// The newest release, once one newer than the daemon is known.
    updates: watch::Receiver<Option<String>>,
    web: WebHandle,
}

impl Attached {
    fn new(
        engine: Engine,
        wr: OwnedWriteHalf,
        shutdown: Arc<Notify>,
        updates: watch::Receiver<Option<String>>,
        web: WebHandle,
    ) -> Self {
        Attached {
            engine,
            wr,
            shutdown,
            seqs: HashMap::new(),
            updates,
            web,
        }
    }

    async fn run(
        mut self,
        mut requests: mpsc::Receiver<ClientMsg>,
        away: Option<AwayDigest>,
    ) -> Result<(), FrameError> {
        // Subscribe first, then read state: nothing can fall in between.
        let mut events = self.engine.subscribe();
        let welcome = welcome(&self.engine, away);
        self.send(&welcome).await?;
        self.send_all_snapshots().await?;
        self.send_update().await?;
        self.send_web().await?;
        // Replies that arrive after later requests have been answered.
        let (late, mut replies) = mpsc::channel(8);
        // Unbounded, as waiting for a place would stall the client's input.
        let (git_jobs, queued) = mpsc::unbounded_channel();
        tokio::spawn(run_git_jobs(
            self.engine.clone(),
            Arc::clone(&self.shutdown),
            queued,
            late.clone(),
        ));

        loop {
            tokio::select! {
                msg = requests.recv() => {
                    let Some(msg) = msg else { return Ok(()) };
                    let reply = match msg {
                        msg @ (ClientMsg::SetWeb { .. }
                        | ClientMsg::WebPair { .. }
                        | ClientMsg::WebCancelPair
                        | ClientMsg::WebRevoke { .. }) => {
                            // Always some: the pattern above is the same set.
                            let Some(op) = WebOp::from_msg(&msg) else { continue };
                            // Sent even when nothing changed, as the answer.
                            if self.web.request(op).await.is_some() {
                                self.send_web().await?;
                            }
                            ServerMsg::Ok
                        }
                        msg if waits_on_network(&msg) => {
                            let late = late.clone();
                            let started = off_connection(&self.engine, msg, move |reply| {
                                // Fails only if this connection is gone.
                                let _ = late.blocking_send(reply);
                            });
                            started.map_or_else(|e| no_thread(&e), |()| ServerMsg::Ok)
                        }
                        msg if runs_git(&msg) => {
                            // Fails only if the runtime is shutting down.
                            let _ = git_jobs.send(msg);
                            ServerMsg::Ok
                        }
                        msg => handle(&self.engine, msg, &self.shutdown),
                    };
                    if reply != ServerMsg::Ok {
                        self.send(&reply).await?;
                    }
                }
                Some(reply) = replies.recv() => self.send(&reply).await?,
                Ok(()) = self.updates.changed() => self.send_update().await?,
                Ok(()) = self.web.status.changed() => self.send_web().await?,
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

    async fn send_update(&mut self) -> Result<(), FrameError> {
        let latest = self.updates.borrow_and_update().clone();
        match latest {
            Some(latest) => self.send(&ServerMsg::UpdateAvailable { latest }).await,
            None => Ok(()),
        }
    }

    async fn send_web(&mut self) -> Result<(), FrameError> {
        let status = self.web.status.borrow_and_update().clone();
        self.send(&ServerMsg::Web(status)).await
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
            EngineEvent::WorkspaceAdded(info) => self.send(&ServerMsg::WorkspaceAdded(info)).await,
            EngineEvent::WorkspaceUpdated(info) => {
                self.send(&ServerMsg::WorkspaceUpdated(info)).await
            }
            EngineEvent::WorkspaceRemoved(workspace) => {
                self.send(&ServerMsg::WorkspaceRemoved { workspace }).await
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
