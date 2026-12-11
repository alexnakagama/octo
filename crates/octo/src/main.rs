//! The `octo` command: attach (default), server, new, ls, hook, kill-server.

mod config;
mod hook;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use octo_client::{ClientError, connect, connect_or_start, server_pid};
use octo_protocol::{
    ClientKind, ClientMsg, ENV_PANE_ID, PaneId, PaneInfo, ServerMsg, SpawnRequest, paths,
};
use octo_tui::NotifyStyle;

#[derive(Parser)]
#[command(
    name = "octo",
    version,
    about = "A terminal multiplexer for coding agents"
)]
struct Cli {
    /// Session name; each session has its own daemon and socket.
    #[arg(
        long,
        short,
        global = true,
        env = "OCTO_SESSION",
        default_value = "default"
    )]
    session: String,

    /// How the UI notifies you that a pane is waiting: off, bell, osc9 or osc777.
    #[arg(long, global = true, env = "OCTO_NOTIFY", default_value = "osc777")]
    notify: NotifyStyle,

    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Open the interactive UI (default). Starts the daemon if needed.
    Attach,
    /// Run the daemon.
    Server {
        /// Detach from the terminal and log to a file (used by autostart).
        #[arg(long)]
        daemon: bool,
    },
    /// Start an agent in a new pane.
    New {
        /// Agent profile: claude, codex, shell.
        #[arg(default_value = "shell")]
        profile: String,
        /// Display name for the pane.
        #[arg(long)]
        name: Option<String>,
        /// Run the agent in its own git worktree and branch.
        #[arg(long)]
        worktree: bool,
        /// Initial task for the agent. Not saved: a restored pane doesn't get it again.
        #[arg(short, long)]
        prompt: Option<String>,
        /// Command to run instead of the profile's.
        #[arg(last = true)]
        command: Vec<String>,
    },
    /// List panes.
    Ls,
    /// Type text into a running pane, then press Enter.
    Send {
        /// Pane id or name.
        pane: String,
        /// Text to type.
        text: String,
        /// Don't press Enter after the text.
        #[arg(long)]
        no_enter: bool,
    },
    /// Report agent state from an agent's hook (see docs/agents.md).
    Hook {
        /// working | waiting | idle, or an agent event name such as
        /// UserPromptSubmit, Notification or Stop.
        event: String,
        /// Extra arguments passed by the agent; ignored.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
        rest: Vec<String>,
    },
    /// Stop the daemon and every agent in it. The panes come back the next
    /// time it starts.
    KillServer {
        /// Also discard the saved panes. Worktrees are left on disk.
        #[arg(long)]
        forget: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // Detach from the terminal's session before anything else, so closing
    // the terminal can't take the daemon (and its agents) down.
    if let Some(Cmd::Server { daemon: true }) = cli.command
        && let Err(e) = nix::unistd::setsid()
    {
        eprintln!("octo: setsid failed: {e}");
    }
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("octo: failed to start runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(cli)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("octo: {e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<()> {
    let socket = paths::socket_path(&cli.session);
    let command = cli.command.unwrap_or(Cmd::Attach);
    // A broken config stops everything but the commands that must keep
    // working without it: agent hooks and stopping the daemon.
    let config = match command {
        Cmd::Hook { .. } | Cmd::KillServer { .. } => config::Config::default(),
        _ => config::load(&paths::config_path())?,
    };
    match command {
        Cmd::Attach => attach(&cli.session, &socket, cli.notify, config).await,
        Cmd::Server { daemon } => server(&cli.session, socket, daemon, config).await,
        Cmd::New {
            profile,
            name,
            worktree,
            prompt,
            command,
        } => {
            let req = SpawnRequest {
                command,
                name,
                cwd: current_dir(),
                worktree,
                prompt,
                ..SpawnRequest::profile(profile)
            };
            new_pane(&cli.session, &socket, req).await
        }
        Cmd::Ls => list(&socket).await,
        Cmd::Send {
            pane,
            text,
            no_enter,
        } => send(&socket, &pane, &text, !no_enter).await,
        Cmd::Hook { event, .. } => {
            hook::run(&event).await;
            Ok(())
        }
        Cmd::KillServer { forget } => {
            kill_server(&socket).await?;
            if forget {
                forget_panes(&paths::state_path(&cli.session))?;
            }
            Ok(())
        }
    }
}

fn current_dir() -> Option<String> {
    std::env::current_dir()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

/// Starts `octo server --daemon` for this session in the background.
fn start_daemon(session: &str) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    Command::new(exe)
        .args(["--session", session, "server", "--daemon"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

async fn attach(
    session: &str,
    socket: &Path,
    notify: NotifyStyle,
    config: config::Config,
) -> Result<()> {
    if std::env::var_os(ENV_PANE_ID).is_some() {
        bail!("already inside an octo pane; refusing to nest (unset {ENV_PANE_ID} to override)");
    }
    let (conn, welcome) =
        connect_or_start(socket, ClientKind::Attach, || start_daemon(session)).await?;
    let opts = octo_tui::TuiOptions {
        cwd: current_dir(),
        notify,
        prefix: config.prefix,
        layout: config.layout,
    };
    let exit = octo_tui::run(conn, welcome, opts).await?;
    match exit {
        octo_tui::Exit::Detached => println!("[detached from session `{session}`]"),
        octo_tui::Exit::ServerClosed => println!("[server for session `{session}` exited]"),
    }
    Ok(())
}

async fn server(
    session: &str,
    socket: PathBuf,
    daemon: bool,
    config: config::Config,
) -> Result<()> {
    let filter = tracing_subscriber::EnvFilter::try_from_env("OCTO_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    if daemon {
        let log = paths::log_path(session);
        if let Some(dir) = log.parent() {
            octo_server::ensure_private_dir(dir)?;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .with_context(|| format!("opening log {}", log.display()))?;
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }
    octo_server::run(octo_server::ServerConfig {
        socket_path: socket,
        agent_hooks: agent_hooks_exe(config.agent_hooks),
        notifier: octo_server::Notifier::from_env(
            notify_cmd(std::env::var("OCTO_NOTIFY_CMD").ok(), config.notify_cmd).as_deref(),
        ),
        state_path: Some(paths::state_path(session)),
        profiles: octo_core::profile::merge(octo_core::profile::builtin(), config.profiles),
    })
    .await?;
    Ok(())
}

/// The executable that injected agent hooks call, unless `OCTO_AGENT_HOOKS`
/// or the config file turns them off. The env var wins.
fn agent_hooks_exe(config: Option<bool>) -> Option<PathBuf> {
    let value = std::env::var("OCTO_AGENT_HOOKS").ok();
    if !hooks_setting(value.as_deref(), config) {
        return None;
    }
    std::env::current_exe().ok()
}

/// `OCTO_AGENT_HOOKS` if set, else the config file, else on.
fn hooks_setting(env: Option<&str>, config: Option<bool>) -> bool {
    match env {
        Some(_) => hooks_enabled(env),
        None => config.unwrap_or(true),
    }
}

/// `OCTO_NOTIFY_CMD` if set, else the config file's `notify_cmd`.
fn notify_cmd(env: Option<String>, config: Option<String>) -> Option<String> {
    env.or(config)
}

fn hooks_enabled(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        ["off", "0", "false"]
            .iter()
            .any(|off| v.eq_ignore_ascii_case(off))
    })
}

async fn new_pane(session: &str, socket: &Path, req: SpawnRequest) -> Result<()> {
    let (mut conn, _) =
        connect_or_start(socket, ClientKind::Control, || start_daemon(session)).await?;
    match conn.request(&ClientMsg::Spawn(req)).await? {
        ServerMsg::Spawned { pane } => {
            println!("{pane}");
            Ok(())
        }
        ServerMsg::Error { message } => bail!(message),
        other => bail!("unexpected reply: {other:?}"),
    }
}

async fn list(socket: &Path) -> Result<()> {
    let (_, welcome) = match connect(socket, ClientKind::Control).await {
        Err(ClientError::NotRunning) => {
            println!("no server running");
            return Ok(());
        }
        other => other?,
    };
    println!("{:<4} {:<16} {:<9} COMMAND", "ID", "NAME", "STATE");
    for p in welcome.panes {
        println!(
            "{:<4} {:<16} {:<9} {}",
            p.id,
            p.name,
            p.state.label(),
            p.command.join(" ")
        );
    }
    Ok(())
}

/// Resolves a pane id or an exact, unique name.
fn find_pane(panes: &[PaneInfo], target: &str) -> Result<PaneId> {
    if let Ok(n) = target.parse::<u32>() {
        return panes
            .iter()
            .find(|p| p.id.0 == n)
            .map(|p| p.id)
            .with_context(|| format!("no pane with id {n}"));
    }
    let mut matches = panes.iter().filter(|p| p.name == target);
    match (matches.next(), matches.next()) {
        (Some(p), None) => Ok(p.id),
        (Some(_), Some(_)) => bail!("several panes named {target:?}; use the id"),
        _ => bail!("no pane named {target:?}"),
    }
}

/// Types `text` into a pane. Enter goes as a separate input after a short
/// pause, so agent TUIs don't take it as part of a paste.
async fn send(socket: &Path, target: &str, text: &str, enter: bool) -> Result<()> {
    let (mut conn, welcome) = match connect(socket, ClientKind::Control).await {
        Err(ClientError::NotRunning) => bail!("no server running"),
        other => other?,
    };
    let pane = find_pane(&welcome.panes, target)?;
    let input = |data: &[u8]| ClientMsg::Input {
        pane,
        data: data.to_vec(),
    };
    expect_ok(conn.request(&input(text.as_bytes())).await?)?;
    if enter {
        tokio::time::sleep(Duration::from_millis(100)).await;
        expect_ok(conn.request(&input(b"\r")).await?)?;
    }
    Ok(())
}

fn expect_ok(reply: ServerMsg) -> Result<()> {
    match reply {
        ServerMsg::Error { message } => bail!(message),
        _ => Ok(()),
    }
}

async fn kill_server(socket: &Path) -> Result<()> {
    match connect(socket, ClientKind::Control).await {
        Ok((mut conn, _)) => {
            conn.request(&ClientMsg::Shutdown).await?;
            // The reply comes before the server has saved its panes.
            wait_for_exit(socket).await?;
        }
        Err(ClientError::NotRunning) => {
            println!("no server running");
            return Ok(());
        }
        // A server from another build won't take our messages.
        Err(ClientError::Rejected(m)) if m.starts_with("protocol mismatch") => {
            terminate_server(socket).await?;
        }
        Err(e) => return Err(e.into()),
    }
    println!("server stopped");
    Ok(())
}

/// Stops the server with SIGTERM, which it handles like `Shutdown`, and waits
/// for it to stop listening.
async fn terminate_server(socket: &Path) -> Result<()> {
    let pid = server_pid(socket)
        .await?
        // 0 and negative ids would signal whole process groups.
        .filter(|pid| *pid > 0)
        .context("can't find the server's process id; stop it with `kill`")?;
    kill(Pid::from_raw(pid), Signal::SIGTERM)
        .with_context(|| format!("stopping the server (pid {pid})"))?;
    wait_for_exit(socket).await
}

/// Waits for the server to stop listening.
async fn wait_for_exit(socket: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !matches!(server_pid(socket).await, Err(ClientError::NotRunning)) {
        if Instant::now() > deadline {
            bail!("the server is still running");
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Ok(())
}

/// Deletes the saved panes, so the next server starts empty.
fn forget_panes(state: &Path) -> Result<()> {
    match std::fs::remove_file(state) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("removing {}", state.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(id: u32, name: &str) -> PaneInfo {
        PaneInfo {
            id: PaneId(id),
            name: name.to_owned(),
            command: vec![],
            cwd: None,
            state: octo_protocol::AgentState::Idle,
            title: None,
            branch: None,
            changes: None,
            restored: false,
        }
    }

    #[test]
    fn find_pane_by_id_or_unique_name() {
        let panes = [pane(1, "claude"), pane(2, "shell"), pane(3, "shell")];
        assert_eq!(find_pane(&panes, "1").unwrap(), PaneId(1));
        assert_eq!(find_pane(&panes, "claude").unwrap(), PaneId(1));
        assert_eq!(find_pane(&panes, "3").unwrap(), PaneId(3));
        let e = find_pane(&panes, "9").unwrap_err().to_string();
        assert!(e.contains("no pane"), "{e}");
        let e = find_pane(&panes, "nope").unwrap_err().to_string();
        assert!(e.contains("no pane"), "{e}");
        let e = find_pane(&panes, "shell").unwrap_err().to_string();
        assert!(e.contains("several panes named"), "{e}");
    }

    #[test]
    fn hooks_enabled_unless_explicitly_off() {
        for value in [None, Some(""), Some("on"), Some("1")] {
            assert!(hooks_enabled(value), "{value:?}");
        }
        for value in ["off", "0", "false", "OFF", "False"] {
            assert!(!hooks_enabled(Some(value)), "{value}");
        }
    }

    #[test]
    fn env_wins_over_the_config_file() {
        assert!(hooks_setting(None, None));
        assert!(!hooks_setting(None, Some(false)));
        assert!(hooks_setting(Some("on"), Some(false)));
        assert!(!hooks_setting(Some("off"), Some(true)));

        let some = |s: &str| Some(s.to_owned());
        assert_eq!(notify_cmd(some("a"), some("b")), some("a"));
        assert_eq!(notify_cmd(None, some("b")), some("b"));
        assert_eq!(notify_cmd(None, None), None);
    }
}
