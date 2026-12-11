//! The octo daemon (ADR 0001): accepts client connections on a Unix socket
//! and translates protocol messages into [`octo_core::Engine`] calls.

mod connection;
mod notify;

pub use notify::Notifier;

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use octo_core::{Engine, EngineConfig, EngineEvent};
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::Notify;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::MissedTickBehavior;

/// How often time-based agent state is re-evaluated.
const TICK: Duration = Duration::from_millis(250);

/// How often the changes in agent worktrees are re-measured.
const CHANGES_TICK: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub socket_path: PathBuf,
    /// octo executable used by injected agent hooks; None disables them.
    pub agent_hooks: Option<PathBuf>,
    /// How to announce a waiting pane while no client is attached.
    pub notifier: Notifier,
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
        ..EngineConfig::default()
    });
    let shutdown = Arc::new(Notify::new());
    let attached = Arc::new(AtomicUsize::new(0));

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

    let notifications = (config.notifier != Notifier::Off).then(|| {
        tokio::spawn(notify_while_detached(
            engine.clone(),
            config.notifier,
            Arc::clone(&attached),
        ))
    });

    let mut sigterm = signal(SignalKind::terminate()).map_err(io_err(&path))?;
    let mut sigint = signal(SignalKind::interrupt()).map_err(io_err(&path))?;

    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let engine = engine.clone();
                    let shutdown = Arc::clone(&shutdown);
                    let attached = Arc::clone(&attached);
                    tokio::spawn(async move {
                        let served = connection::serve(engine, stream, shutdown, attached);
                        if let Err(e) = served.await {
                            tracing::debug!("connection ended: {e}");
                        }
                    });
                }
                Err(e) => tracing::warn!("accept failed: {e}"),
            },
            () = shutdown.notified() => break,
            _ = sigterm.recv() => break,
            _ = sigint.recv() => break,
        }
    }

    tracing::info!("server shutting down");
    ticker.abort();
    changes.abort();
    if let Some(task) = notifications {
        task.abort();
    }
    engine.shutdown();
    let _ = std::fs::remove_file(&path);
    Ok(())
}

/// Runs the notifier when a pane starts waiting and no client is attached.
async fn notify_while_detached(engine: Engine, notifier: Notifier, attached: Arc<AtomicUsize>) {
    let mut events = engine.subscribe();
    let mut watcher = notify::Watcher::default();
    loop {
        match events.recv().await {
            Ok(EngineEvent::PaneUpdated(info)) => {
                let clients = attached.load(Ordering::Relaxed);
                if watcher.observe(&info, clients, Instant::now())
                    && let Some(cmd) = notify::command(&notifier, &info)
                {
                    tokio::spawn(notify::fire(cmd));
                }
            }
            // A new pane isn't waiting yet; this only records its state.
            Ok(EngineEvent::PaneAdded(info)) => {
                let clients = attached.load(Ordering::Relaxed);
                watcher.observe(&info, clients, Instant::now());
            }
            Ok(EngineEvent::PaneRemoved(pane)) => watcher.forget(pane),
            Ok(EngineEvent::Output { .. } | EngineEvent::Snapshot(_)) => {}
            Err(RecvError::Lagged(n)) => {
                tracing::debug!("notifier lagged by {n} events, resyncing");
                watcher.resync(&engine.panes());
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
