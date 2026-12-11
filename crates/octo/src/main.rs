//! The `octo` command: attach (default), server, new, ls, hook, kill-server.

mod hook;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use octo_client::{ClientError, connect, connect_or_start};
use octo_protocol::{ClientKind, ClientMsg, ENV_PANE_ID, ServerMsg, SpawnRequest, paths};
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
        /// Command to run instead of the profile's.
        #[arg(last = true)]
        command: Vec<String>,
    },
    /// List panes.
    Ls,
    /// Report agent state from an agent's hook (see docs/agents.md).
    Hook {
        /// working | waiting | idle, or an agent event name such as
        /// UserPromptSubmit, Notification or Stop.
        event: String,
        /// Extra arguments passed by the agent; ignored.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
        rest: Vec<String>,
    },
    /// Stop the daemon and every agent in it.
    KillServer,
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
    match cli.command.unwrap_or(Cmd::Attach) {
        Cmd::Attach => attach(&cli.session, &socket, cli.notify).await,
        Cmd::Server { daemon } => server(&cli.session, socket, daemon).await,
        Cmd::New {
            profile,
            name,
            worktree,
            command,
        } => {
            let req = SpawnRequest {
                command,
                name,
                cwd: current_dir(),
                worktree,
                ..SpawnRequest::profile(profile)
            };
            new_pane(&cli.session, &socket, req).await
        }
        Cmd::Ls => list(&socket).await,
        Cmd::Hook { event, .. } => {
            hook::run(&event).await;
            Ok(())
        }
        Cmd::KillServer => kill_server(&socket).await,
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

async fn attach(session: &str, socket: &Path, notify: NotifyStyle) -> Result<()> {
    if std::env::var_os(ENV_PANE_ID).is_some() {
        bail!("already inside an octo pane; refusing to nest (unset {ENV_PANE_ID} to override)");
    }
    let (conn, welcome) =
        connect_or_start(socket, ClientKind::Attach, || start_daemon(session)).await?;
    let opts = octo_tui::TuiOptions {
        cwd: current_dir(),
        notify,
    };
    let exit = octo_tui::run(conn, welcome, opts).await?;
    match exit {
        octo_tui::Exit::Detached => println!("[detached from session `{session}`]"),
        octo_tui::Exit::ServerClosed => println!("[server for session `{session}` exited]"),
    }
    Ok(())
}

async fn server(session: &str, socket: PathBuf, daemon: bool) -> Result<()> {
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
    })
    .await?;
    Ok(())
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

async fn kill_server(socket: &Path) -> Result<()> {
    let mut conn = match connect(socket, ClientKind::Control).await {
        Err(ClientError::NotRunning) => {
            println!("no server running");
            return Ok(());
        }
        other => other?.0,
    };
    conn.request(&ClientMsg::Shutdown).await?;
    println!("server stopped");
    Ok(())
}
