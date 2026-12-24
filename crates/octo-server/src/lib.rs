//! The octo daemon (ADR 0001): accepts client connections on a Unix socket
//! and translates protocol messages into [`octo_core::Engine`] calls.

mod awake;
mod away;
mod connection;
mod notify;
mod push;
mod update;
mod wait;
mod web;

pub use awake::AwakeConfig;
pub use notify::Notifier;
pub use push::PushConfig;
pub use web::{WebBind, WebConfig};

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use octo_core::manifest::{self, Manifest, SavedPane};
use octo_core::profile::AgentProfile;
use octo_core::{Engine, EngineConfig, EngineEvent};
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::time::MissedTickBehavior;

/// How often time-based agent state is re-evaluated.
const TICK: Duration = Duration::from_millis(250);

/// How often the changes in agent worktrees are re-measured, while they are in
/// use.
const CHANGES_TICK: Duration = Duration::from_secs(2);

/// How often GitHub is asked about the panes' pull requests.
const PR_TICK: Duration = Duration::from_secs(60);

/// How often the daemon looks whether the release answer has gone stale.
const UPDATE_TICK: Duration = Duration::from_secs(10 * 60);

/// How long pane changes are collected before they are saved together.
const SAVE_DELAY: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub socket_path: PathBuf,
    /// octo executable used by injected agent hooks; None disables them.
    pub agent_hooks: Option<PathBuf>,
    /// How to announce a waiting pane while no client is attached.
    pub notifier: Notifier,
    /// Where panes are saved, to be restored at the next start; None disables
    /// both.
    pub state_path: Option<PathBuf>,
    /// The agents a pane can be spawned from, in menu order.
    pub profiles: Vec<AgentProfile>,
    /// Changed files that don't count as overlapping between worktrees.
    pub overlap_ignore: Vec<String>,
    /// Where the newest release is remembered; None disables the check, and
    /// with it all network access for it.
    pub update_cache: Option<PathBuf>,
    /// The phone view; None leaves it unavailable.
    pub web: Option<WebConfig>,
    /// Where to push that a pane is waiting; None pushes nothing.
    pub push: Option<PushConfig>,
    /// Keep the computer awake while agents work; None leaves sleep alone.
    pub awake: Option<AwakeConfig>,
}

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("a server is already running at {0}")]
    AlreadyRunning(PathBuf),
    #[error("i/o error on {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> ServerError + '_ {
    move |source| ServerError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Runs the daemon until a client sends `Shutdown` or a SIGTERM/SIGINT arrives.
pub async fn run(config: ServerConfig) -> Result<(), ServerError> {
    let path = config.socket_path;
    let listener = bind(&path).await?;
    tracing::info!(socket = %path.display(), "server listening");

    let engine = Engine::new(EngineConfig {
        socket_path: Some(path.clone()),
        agent_hooks: config.agent_hooks,
        profiles: config.profiles,
        overlap_ignore: config.overlap_ignore,
        ..EngineConfig::default()
    });
    // Before accepting connections, so the first client sees every pane.
    let persistence = match config.state_path {
        Some(state_path) => start_persistence(&engine, state_path).await,
        None => None,
    };
    let actions = Arc::default();
    let mut web = web::WebControl::new(config.web, engine.clone(), Arc::clone(&actions));
    if web.wanted_at_start() {
        web.set(true).await;
    }
    let (web_requests, mut web_wanted) = mpsc::channel::<web::WebRequest>(8);
    let web_handle = web::WebHandle {
        requests: web_requests,
        status: web.subscribe(),
    };
    let pushes = config.push.map(|cfg| {
        tokio::spawn(push::push_when_waiting(
            engine.clone(),
            cfg,
            web.subscribe(),
            actions,
        ))
    });
    let awake = config
        .awake
        .map(|cfg| tokio::spawn(awake::stay_awake(engine.clone(), cfg)));
    let shutdown = Arc::new(Notify::new());
    let presence = connection::Presence::default();

    let ticker = {
        let engine = engine.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(TICK);
            loop {
                interval.tick().await;
                engine.tick(Instant::now());
            }
        })
    };

    let changes = {
        let engine = engine.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(CHANGES_TICK);
            interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                let engine = engine.clone();
                // Awaited, so a slow repository never has two refreshes running.
                if let Err(e) = tokio::task::spawn_blocking(move || engine.refresh_changes()).await
                {
                    tracing::warn!("refreshing worktree changes failed: {e}");
                }
            }
        })
    };

    let pull_requests = tokio::spawn(poll_pull_requests(engine.clone()));

    // The sender outlives the loop below, whether or not anything checks.
    let (announce, updates) = watch::channel(None);
    let releases = config
        .update_cache
        .map(|cache| tokio::spawn(poll_releases(cache, announce.clone())));

    // Also with the notifier off: it feeds the away log.
    let notifications = tokio::spawn(notify_while_detached(
        engine.clone(),
        config.notifier,
        presence.clone(),
    ));

    let mut sigterm = signal(SignalKind::terminate()).map_err(io_err(&path))?;
    let mut sigint = signal(SignalKind::interrupt()).map_err(io_err(&path))?;

    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let engine = engine.clone();
                    let shutdown = Arc::clone(&shutdown);
                    let presence = presence.clone();
                    let updates = updates.clone();
                    let web = web_handle.clone();
                    tokio::spawn(async move {
                        let served =
                            connection::serve(engine, stream, shutdown, presence, updates, web);
                        if let Err(e) = served.await {
                            tracing::debug!("connection ended: {e}");
                        }
                    });
                }
                Err(e) => tracing::warn!("accept failed: {e}"),
            },
            Some(request) = web_wanted.recv() => {
                let status = web.apply(request.op).await;
                // Fails only if the connection is gone.
                let _ = request.reply.send(status);
            }
            () = shutdown.notified() => break,
            _ = sigterm.recv() => break,
            _ = sigint.recv() => break,
        }
    }

    tracing::info!("server shutting down");
    drop(web);
    ticker.abort();
    changes.abort();
    pull_requests.abort();
    notifications.abort();
    if let Some(task) = awake {
        // Awaited, so the lock is released before the daemon is gone.
        task.abort();
        let _ = task.await;
    }
    if let Some(task) = pushes {
        task.abort();
    }
    if let Some(task) = releases {
        task.abort();
    }
    // Finished first, so the panes closed by the shutdown stay saved.
    if let Some((stop, task)) = persistence {
        let _ = stop.send(());
        if let Err(e) = task.await {
            tracing::warn!("saving panes failed: {e}");
        }
    }
    engine.shutdown();
    let _ = std::fs::remove_file(&path);
    Ok(())
}

/// Keeps the status of the panes' pull requests current. Each poll waits on
/// the network, so it gets a thread of its own: unlike `spawn_blocking`, that
/// does not hold up daemon shutdown.
async fn poll_pull_requests(engine: Engine) {
    let mut interval = tokio::time::interval(PR_TICK);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        let (done, finished) = oneshot::channel();
        let engine = engine.clone();
        let started = std::thread::Builder::new()
            .name("poll-prs".to_owned())
            .spawn(move || {
                engine.refresh_prs();
                // Fails only if the daemon is shutting down.
                let _ = done.send(());
            });
        // Awaited, so a slow network never has two polls running.
        match started {
            Ok(_) => {
                if finished.await.is_err() {
                    tracing::warn!("polling pull requests failed");
                }
            }
            Err(e) => tracing::warn!("cannot poll pull requests: {e}"),
        }
    }
}

/// Announces releases newer than this daemon. Like [`poll_pull_requests`],
/// each check gets a thread of its own so it never holds up shutdown.
async fn poll_releases(cache: PathBuf, announce: watch::Sender<Option<String>>) {
    let mut interval = tokio::time::interval(UPDATE_TICK);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        let (done, finished) = oneshot::channel();
        let cache = cache.clone();
        let started = std::thread::Builder::new()
            .name("release-check".to_owned())
            .spawn(move || {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs());
                // Fails only if the daemon is shutting down.
                let _ = done.send(update::check(&cache, now, update::fetch_latest));
            });
        if let Err(e) = started {
            tracing::warn!("cannot check for releases: {e}");
            continue;
        }
        let Ok(Some(latest)) = finished.await else {
            continue;
        };
        if octo_protocol::version::is_newer(&latest, env!("CARGO_PKG_VERSION")) {
            announce.send_if_modified(|current| {
                let changed = current.as_ref() != Some(&latest);
                *current = Some(latest);
                changed
            });
        }
    }
}

/// Restores the panes saved at `path`, then keeps the file up to date until
/// told to stop. Does neither if the file can't be understood, so that it is
/// never overwritten.
async fn start_persistence(
    engine: &Engine,
    path: PathBuf,
) -> Option<(oneshot::Sender<()>, tokio::task::JoinHandle<()>)> {
    let events = engine.subscribe();
    let restored = {
        let engine = engine.clone();
        let path = path.clone();
        tokio::task::spawn_blocking(move || restore_panes(&engine, &path)).await
    };
    let repos = match restored {
        Ok(Ok(repos)) => repos,
        Ok(Err(e)) => {
            tracing::error!(path = %path.display(), "not restoring or saving panes: {e}");
            return None;
        }
        Err(e) => {
            tracing::error!("restoring panes failed: {e}");
            return None;
        }
    };
    let (stop, stopped) = oneshot::channel();
    let task = tokio::spawn(save_on_change(engine.clone(), path, events, repos, stopped));
    Some((stop, task))
}

/// Starts every saved pane, plus a shell in each worktree that none of them
/// owns. Returns the repositories to keep searching for such worktrees.
fn restore_panes(engine: &Engine, path: &Path) -> Result<Vec<PathBuf>, manifest::ManifestError> {
    let saved = manifest::load(path)?;
    let ids = engine.restore_workspaces(&saved.workspaces);
    for pane in &saved.panes {
        // An index out of range falls back to the lowest id.
        let workspace = ids.get(pane.workspace).or(ids.first()).copied();
        let Some(workspace) = workspace else { continue };
        if let Err(e) = engine.restore(pane, workspace) {
            tracing::error!(name = %pane.name, "restore failed: {e}");
        }
    }
    let mut repos = saved.repos;
    merge_repos(&mut repos, &saved.panes);
    let known: Vec<PathBuf> = saved
        .panes
        .iter()
        .filter_map(|p| p.worktree.as_ref())
        .map(|wt| wt.path.clone())
        .collect();
    for result in engine.restore_orphans(&repos, &known) {
        if let Err(e) = result {
            tracing::error!("restoring an orphaned worktree failed: {e}");
        }
    }
    Ok(repos)
}

/// Adds the repositories of `panes` to `repos` and drops those that are gone.
fn merge_repos(repos: &mut Vec<PathBuf>, panes: &[SavedPane]) {
    for wt in panes.iter().filter_map(|p| p.worktree.as_ref()) {
        if !repos.contains(&wt.repo) {
            repos.push(wt.repo.clone());
        }
    }
    repos.retain(|repo| repo.is_dir());
}

/// Saves the panes now, after every change to them, and a last time when
/// `stop` fires.
async fn save_on_change(
    engine: Engine,
    path: PathBuf,
    mut events: broadcast::Receiver<EngineEvent>,
    mut repos: Vec<PathBuf>,
    mut stop: oneshot::Receiver<()>,
) {
    let mut written = None;
    let mut stopping = false;
    loop {
        let (workspaces, panes) = engine.saved();
        merge_repos(&mut repos, &panes);
        let current = Manifest {
            repos: repos.clone(),
            workspaces,
            panes,
            ..Manifest::default()
        };
        // Most updates (e.g. agent state) change nothing that is saved.
        if written.as_ref() != Some(&current) {
            let path = path.clone();
            let manifest = current.clone();
            match tokio::task::spawn_blocking(move || manifest::save(&path, &manifest)).await {
                Ok(Ok(())) => written = Some(current),
                Ok(Err(e)) => tracing::warn!("saving panes failed: {e}"),
                Err(e) => tracing::warn!("saving panes failed: {e}"),
            }
        }
        if stopping {
            break;
        }
        tokio::select! {
            _ = &mut stop => stopping = true,
            () = pane_change(&mut events) => {
                tokio::time::sleep(SAVE_DELAY).await;
                // Everything up to here is covered by the next save.
                events = events.resubscribe();
            }
        }
    }
}

/// Waits until a pane or workspace is added, updated or removed.
async fn pane_change(events: &mut broadcast::Receiver<EngineEvent>) {
    loop {
        match events.recv().await {
            Ok(EngineEvent::Output { .. } | EngineEvent::Snapshot(_)) => {}
            Ok(
                EngineEvent::PaneAdded(_)
                | EngineEvent::PaneUpdated(_)
                | EngineEvent::PaneRemoved(_)
                | EngineEvent::WorkspaceAdded(_)
                | EngineEvent::WorkspaceUpdated(_)
                | EngineEvent::WorkspaceRemoved(_),
            )
            | Err(RecvError::Lagged(_)) => return,
            // No more changes can happen; only `stop` is left to wait for.
            Err(RecvError::Closed) => std::future::pending().await,
        }
    }
}

/// Watches the panes for the away log, and runs the notifier when a pane starts
/// waiting, or its pull request gets into trouble, and no client is attached.
async fn notify_while_detached(engine: Engine, notifier: Notifier, presence: connection::Presence) {
    let mut events = engine.subscribe();
    let mut watcher = notify::Watcher::default();
    loop {
        match events.recv().await {
            Ok(EngineEvent::PaneUpdated(info)) => {
                web::lock(&presence.log).observe(&info);
                let clients = presence.count.load(Ordering::Relaxed);
                if let Some(reason) = watcher.observe(&info, clients, Instant::now())
                    && let Some(cmd) = notify::command(&notifier, &info, reason)
                {
                    tokio::spawn(notify::fire(cmd));
                }
            }
            // A new pane isn't waiting yet; this only records its state.
            Ok(EngineEvent::PaneAdded(info)) => {
                web::lock(&presence.log).observe(&info);
                let clients = presence.count.load(Ordering::Relaxed);
                watcher.observe(&info, clients, Instant::now());
            }
            Ok(EngineEvent::PaneRemoved(pane)) => watcher.forget(pane),
            Ok(
                EngineEvent::Output { .. }
                | EngineEvent::Snapshot(_)
                | EngineEvent::WorkspaceAdded(_)
                | EngineEvent::WorkspaceUpdated(_)
                | EngineEvent::WorkspaceRemoved(_),
            ) => {}
            Err(RecvError::Lagged(n)) => {
                tracing::debug!("notifier lagged by {n} events, resyncing");
                let panes = engine.panes();
                let mut log = web::lock(&presence.log);
                panes.iter().for_each(|p| log.observe(p));
                drop(log);
                watcher.resync(&panes);
            }
            Err(RecvError::Closed) => break,
        }
    }
}

/// Creates `dir` if needed and makes it private (mode 0700), including when it
/// already existed. Fails if we can't change its mode, e.g. because another
/// user owns it, so a pre-created directory can't be used to intercept the
/// socket.
pub fn ensure_private_dir(dir: &Path) -> Result<(), ServerError> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(io_err(dir))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(io_err(dir))
}

/// Creates the private socket directory, clears a stale socket, and binds.
async fn bind(path: &Path) -> Result<UnixListener, ServerError> {
    if let Some(dir) = path.parent() {
        ensure_private_dir(dir)?;
    }
    if path.exists() {
        if UnixStream::connect(path).await.is_ok() {
            return Err(ServerError::AlreadyRunning(path.to_owned()));
        }
        std::fs::remove_file(path).map_err(io_err(path))?;
    }
    let listener = UnixListener::bind(path).map_err(io_err(path))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(io_err(path))?;
    Ok(listener)
}
