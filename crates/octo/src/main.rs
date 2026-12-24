//! The `octo` command: attach (default), server, new, ls, hook, statusline,
//! kill-server, and the hidden proxy.

mod config;
mod hook;
mod proxy;
mod statusline;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use octo_client::{ClientError, Remote, connect, connect_or_start, server_pid};
use octo_protocol::{
    ClientKind, ClientMsg, ENV_PANE_ID, PaneId, PaneInfo, ServerMsg, SpawnRequest, WaitFor,
    WorkspaceId, WorkspaceInfo, paths,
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

    /// Use the session on another machine, reached with `ssh`.
    #[arg(long, global = true)]
    host: Option<String>,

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
        /// Start from this GitHub issue, in a worktree. `--prompt` is added to
        /// it as a note. Needs an agent profile such as claude or codex.
        #[arg(long)]
        issue: Option<u64>,
        /// Workspace id or name to start the pane in (default: the first).
        #[arg(long)]
        workspace: Option<String>,
        /// Directory to start in (default: the current one).
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// Command to run instead of the profile's.
        #[arg(last = true)]
        command: Vec<String>,
    },
    /// Manage workspaces.
    #[command(subcommand)]
    Workspace(WorkspaceCmd),
    /// List panes.
    Ls {
        /// Print the panes as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Type text into a running pane, then press Enter.
    Send {
        /// Pane id or name.
        pane: String,
        /// Text to type.
        text: String,
        /// Don't press Enter after the text.
        #[arg(long)]
        no_enter: bool,
        /// Hold the text and send it when the agent's turn ends.
        #[arg(long, conflicts_with = "no_enter")]
        queue: bool,
    },
    /// Give a pane a new name.
    Rename {
        /// Pane id or name.
        pane: String,
        /// The new name.
        name: String,
    },
    /// Block until a pane reaches a state. Exit code: 0 reached, 1 error or
    /// pane closed, 2 timeout, 3 pane exited (and `exited` wasn't a target).
    Wait {
        /// Pane id or name.
        pane: String,
        /// Comma-separated states to wait for: working, waiting, idle, exited.
        #[arg(long, default_value = "waiting,idle")]
        until: String,
        /// First wait for the pane to leave its current state (use after `send`).
        #[arg(long)]
        change: bool,
        /// Give up after this long: seconds, or a number with s, m or h.
        #[arg(long)]
        timeout: Option<String>,
    },
    /// Print a pane's screen as plain text.
    Capture {
        /// Pane id or name.
        pane: String,
        /// Keep only the last N lines.
        #[arg(long)]
        lines: Option<usize>,
        /// Include the scrollback history before the screen.
        #[arg(long)]
        scrollback: bool,
    },
    /// Start an exited pane's agent again in place, resuming its conversation.
    Restart {
        /// Pane id or name.
        pane: String,
        /// Start a new conversation instead of resuming.
        #[arg(long)]
        fresh: bool,
    },
    /// Print the changes in a pane's worktree.
    Diff {
        /// Pane id or name.
        pane: String,
    },
    /// Report agent state from an agent's hook (see docs/agents.md).
    Hook {
        /// working | waiting | idle, or an agent event name such as
        /// UserPromptSubmit, Notification or Stop.
        event: String,
        /// Extra arguments passed by the agent. Codex puts its JSON payload
        /// last; anything else is ignored.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
        rest: Vec<String>,
    },
    /// Claude Code's status line in octo panes: reports the context window,
    /// then runs your own status line (see docs/agents.md).
    Statusline {
        /// The status line command to run after reporting. Without it, the
        /// one in your Claude Code settings.
        command: Option<String>,
    },
    /// Stop the daemon and every agent in it. The panes come back the next
    /// time it starts.
    KillServer {
        /// Also discard the saved panes. Worktrees are left on disk.
        #[arg(long)]
        forget: bool,
    },
    /// Carry a remote client's connection over stdio (run by ssh).
    #[command(hide = true)]
    Proxy {
        /// Start the daemon if none is running.
        #[arg(long)]
        start: bool,
    },
}

#[derive(Subcommand)]
enum WorkspaceCmd {
    /// Create a workspace and print its id.
    New {
        /// Name (default: its id).
        name: Option<String>,
        /// Directory new panes start in.
        #[arg(long)]
        cwd: Option<String>,
    },
    /// List workspaces.
    Ls {
        /// Print the workspaces as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Rename a workspace.
    Rename {
        /// Workspace id or name.
        ws: String,
        /// New name.
        name: String,
    },
    /// Close a workspace and every pane in it.
    Close {
        /// Workspace id or name.
        ws: String,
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
    let is_proxy = matches!(cli.command, Some(Cmd::Proxy { .. }));
    let code = match runtime.block_on(run(cli)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("octo: {e:#}");
            ExitCode::FAILURE
        }
    };
    // The proxy can end with a thread still blocked reading stdin, which
    // dropping the runtime would wait for.
    if is_proxy {
        runtime.shutdown_background();
    }
    code
}

async fn run(cli: Cli) -> Result<ExitCode> {
    let socket = paths::socket_path(&cli.session);
    let command = cli.command.unwrap_or(Cmd::Attach);
    let remote = match cli.host {
        Some(host) => {
            if !allows_host(&command) {
                bail!("--host does not work with this command");
            }
            Some(Remote {
                program: "ssh".into(),
                host,
                session: cli.session.clone(),
            })
        }
        None => None,
    };
    // Everything but the UI runs whole on the other machine.
    if let Some(remote) = &remote
        && !matches!(command, Cmd::Attach)
    {
        return forward(remote).await;
    }
    // A broken config stops everything but the commands that must keep
    // working without it: agent hooks, stopping the daemon, and the proxy,
    // which has no use for it.
    let config = match command {
        Cmd::Hook { .. } | Cmd::Statusline { .. } | Cmd::KillServer { .. } | Cmd::Proxy { .. } => {
            config::Config::default()
        }
        _ => config::load(&paths::config_path())?,
    };
    let result: Result<()> = match command {
        Cmd::Wait {
            pane,
            until,
            change,
            timeout,
        } => {
            let until = parse_until(&until)?;
            let timeout = timeout.as_deref().map(parse_timeout).transpose()?;
            return wait(&socket, &pane, until, change, timeout).await;
        }
        Cmd::Capture {
            pane,
            lines,
            scrollback,
        } => capture(&socket, &pane, lines, scrollback).await,
        Cmd::Diff { pane } => diff(&socket, &pane).await,
        Cmd::Restart { pane, fresh } => restart(&socket, &pane, fresh).await,
        Cmd::Attach => attach(&cli.session, &socket, cli.notify, config, remote).await,
        Cmd::Server { daemon } => server(&cli.session, socket, daemon, config).await,
        Cmd::New {
            profile,
            name,
            worktree,
            prompt,
            issue,
            workspace,
            cwd,
            command,
        } => {
            let req = new_request(
                SpawnRequest {
                    command,
                    name,
                    cwd: spawn_dir(cwd),
                    worktree,
                    prompt,
                    ..SpawnRequest::profile(profile)
                },
                issue,
            );
            new_pane(&cli.session, &socket, req, workspace.as_deref()).await
        }
        Cmd::Workspace(cmd) => workspace(&cli.session, &socket, cmd).await,
        Cmd::Ls { json } => list(&socket, json).await,
        Cmd::Send {
            pane,
            text,
            no_enter,
            queue: false,
        } => send(&socket, &pane, &text, !no_enter).await,
        Cmd::Send { pane, text, .. } => queue(&socket, &pane, text).await,
        Cmd::Rename { pane, name } => rename(&socket, &pane, name).await,
        Cmd::Hook { event, rest } => {
            hook::run(&event, &rest).await;
            Ok(())
        }
        Cmd::Statusline { command } => return Ok(statusline::run(command).await),
        Cmd::KillServer { forget } => {
            kill_server(&socket).await?;
            if forget {
                forget_panes(&paths::state_path(&cli.session))?;
            }
            Ok(())
        }
        Cmd::Proxy { start: true } => proxy::run(&socket, || start_daemon(&cli.session)).await,
        Cmd::Proxy { start: false } => proxy::run(&socket, proxy::no_start).await,
    };
    result.map(|()| ExitCode::SUCCESS)
}

/// The last `n` lines of `text`, or all of it when `n` is `None`.
fn last_lines(text: &str, n: Option<usize>) -> String {
    let Some(n) = n else {
        return text.to_owned();
    };
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// Connects as a script client and resolves `target` to a pane.
async fn control_pane(socket: &Path, target: &str) -> Result<(octo_client::Connection, PaneId)> {
    let (conn, welcome) = match connect(socket, ClientKind::Control).await {
        Err(ClientError::NotRunning) => bail!("no server running"),
        other => other?,
    };
    let pane = find_pane(&welcome.panes, target)?;
    Ok((conn, pane))
}

async fn capture(
    socket: &Path,
    target: &str,
    lines: Option<usize>,
    scrollback: bool,
) -> Result<()> {
    let (mut conn, pane) = control_pane(socket, target).await?;
    match conn
        .request(&ClientMsg::Capture { pane, scrollback })
        .await?
    {
        ServerMsg::Captured { text, .. } => {
            println!("{}", last_lines(&text, lines));
            Ok(())
        }
        ServerMsg::Error { message } => bail!(message),
        other => bail!("unexpected reply: {other:?}"),
    }
}

async fn diff(socket: &Path, target: &str) -> Result<()> {
    let (mut conn, pane) = control_pane(socket, target).await?;
    match conn.request(&ClientMsg::Diff { pane }).await? {
        ServerMsg::Diff {
            text, truncated, ..
        } => {
            print!("{text}");
            if truncated {
                eprintln!("octo: diff truncated");
            }
            Ok(())
        }
        ServerMsg::Error { message } => bail!(message),
        other => bail!("unexpected reply: {other:?}"),
    }
}

async fn restart(socket: &Path, target: &str, fresh: bool) -> Result<()> {
    let (mut conn, pane) = control_pane(socket, target).await?;
    match conn.request(&ClientMsg::Restart { pane, fresh }).await? {
        ServerMsg::Ok => Ok(()),
        ServerMsg::Error { message } => bail!(message),
        other => bail!("unexpected reply: {other:?}"),
    }
}

/// Parses a comma-separated list of states for `octo wait --until`.
fn parse_until(s: &str) -> Result<Vec<WaitFor>> {
    let list = s
        .split(',')
        .map(|part| match part.trim().to_ascii_lowercase().as_str() {
            "working" => Ok(WaitFor::Working),
            "waiting" => Ok(WaitFor::Waiting),
            "idle" => Ok(WaitFor::Idle),
            "exited" => Ok(WaitFor::Exited),
            other => bail!("unknown state {other:?}; use working, waiting, idle or exited"),
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(list)
}

/// Parses `N`, `Ns`, `Nm` or `Nh` into a duration.
fn parse_timeout(s: &str) -> Result<Duration> {
    let s = s.trim();
    let (digits, unit) = match s.char_indices().last() {
        Some((i, c @ ('s' | 'm' | 'h'))) => (&s[..i], c),
        _ => (s, 's'),
    };
    let n: u64 = digits
        .parse()
        .with_context(|| format!("invalid timeout {s:?}; use N, Ns, Nm or Nh"))?;
    let mult = match unit {
        'm' => 60,
        'h' => 3600,
        _ => 1,
    };
    n.checked_mul(mult)
        .map(Duration::from_secs)
        .with_context(|| format!("timeout {s:?} is too large"))
}

/// Blocks until the pane reaches one of `until`. Returns the exit code.
async fn wait(
    socket: &Path,
    target: &str,
    until: Vec<WaitFor>,
    change: bool,
    timeout: Option<Duration>,
) -> Result<ExitCode> {
    let (mut conn, welcome) = match connect(socket, ClientKind::Control).await {
        Err(ClientError::NotRunning) => bail!("no server running"),
        other => other?,
    };
    let pane = find_pane(&welcome.panes, target)?;
    let msg = ClientMsg::Wait {
        pane,
        until: until.clone(),
        change,
    };
    let reply = match timeout {
        Some(t) => match tokio::time::timeout(t, conn.request(&msg)).await {
            Ok(reply) => reply?,
            Err(_) => {
                eprintln!("octo: timed out waiting for {target}");
                return Ok(ExitCode::from(2));
            }
        },
        None => conn.request(&msg).await?,
    };
    match reply {
        ServerMsg::Waited(info) => {
            println!("{}: {}", info.name, info.state.label());
            Ok(if until.iter().any(|w| w.matches(&info.state)) {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(3)
            })
        }
        ServerMsg::Error { message } => bail!(message),
        other => bail!("unexpected reply: {other:?}"),
    }
}

fn current_dir() -> Option<String> {
    std::env::current_dir()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

/// Where `octo new` starts its agent: `--cwd`, else the current directory.
fn spawn_dir(cwd: Option<PathBuf>) -> Option<String> {
    match cwd {
        // The daemon has its own current directory, so send a full path.
        Some(dir) => Some(
            std::path::absolute(&dir)
                .unwrap_or(dir)
                .to_string_lossy()
                .into_owned(),
        ),
        None => current_dir(),
    }
}

/// Whether `--host` makes sense for `command`.
fn allows_host(command: &Cmd) -> bool {
    !matches!(
        command,
        Cmd::Server { .. } | Cmd::Hook { .. } | Cmd::Statusline { .. } | Cmd::Proxy { .. }
    )
}

/// The arguments to run on the other machine: `args` without `--host`.
fn forwarded_args(mut args: impl Iterator<Item = String>) -> Vec<String> {
    let mut kept = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--" {
            kept.push(arg);
            kept.extend(args);
            break;
        }
        if arg == "--host" {
            args.next();
        } else if !arg.starts_with("--host=") {
            kept.push(arg);
        }
    }
    kept
}

/// Runs this same command line on the other machine. Returns its exit code.
async fn forward(remote: &Remote) -> Result<ExitCode> {
    let args = std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| anyhow::anyhow!("argument {arg:?} is not valid UTF-8"))
        })
        .collect::<Result<Vec<_>>>()?;
    let status = remote
        .command(&forwarded_args(args.into_iter()), false)
        .stdin(Stdio::null())
        .status()
        .await
        .context("could not run ssh")?;
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    // The remote shell's "command not found".
    if code == Some(127) {
        eprintln!(
            "octo: {:#}",
            remote_error(&remote.host, ClientError::RemoteMissing)
        );
    }
    Ok(code.map_or(ExitCode::FAILURE, ExitCode::from))
}

/// Installs octo where the remote command looks for it.
const INSTALL: &str = "cargo install --git https://github.com/alexnakagama/octo --locked octo";

/// Why the UI could not reach `host`, and what to do about it.
fn remote_error(host: &str, error: ClientError) -> anyhow::Error {
    match error {
        ClientError::RemoteMissing => {
            anyhow::anyhow!("octo is not installed on {host}. Install it there with: {INSTALL}")
        }
        ClientError::RemoteTooOld => anyhow::anyhow!(
            "octo on {host} is too old for remote sessions. Update it there with: {INSTALL}"
        ),
        ClientError::Rejected(m) if m.starts_with("protocol mismatch") => {
            // The server's own advice doesn't name the host.
            let versions = m.split(". ").next().unwrap_or(&m);
            anyhow::anyhow!(
                "{host}: {versions} (this machine has octo {}). Run `octo --host {host} \
                 kill-server`; if they still differ, install the same version on both.",
                env!("CARGO_PKG_VERSION")
            )
        }
        other => anyhow::anyhow!("{host}: {other}"),
    }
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

/// How the UI gets back to `remote`. It never starts a daemon, so one stopped
/// on purpose stays stopped, and never prompts, as that would draw over the UI.
fn reconnect(remote: Remote) -> octo_tui::Reconnect {
    Box::new(move || {
        let remote = remote.clone();
        Box::pin(async move {
            remote
                .connect(ClientKind::Attach, false, true)
                .await
                .map(|(conn, welcome, _)| (conn, welcome))
        })
    })
}

async fn attach(
    session: &str,
    socket: &Path,
    notify: NotifyStyle,
    config: config::Config,
    remote: Option<Remote>,
) -> Result<()> {
    if std::env::var_os(ENV_PANE_ID).is_some() {
        bail!("already inside an octo pane; refusing to nest (unset {ENV_PANE_ID} to override)");
    }
    let (conn, welcome, cwd, remote) = match remote {
        Some(remote) => {
            let (conn, welcome, info) = remote
                .connect(ClientKind::Attach, true, false)
                .await
                .map_err(|e| remote_error(&remote.host, e))?;
            // A path from this machine would mean nothing there.
            let cwd = Some(info.home.clone()).filter(|home| !home.is_empty());
            let options = octo_tui::RemoteOptions {
                host: remote.host.clone(),
                home: info.home,
                reconnect: reconnect(remote),
            };
            (conn, welcome, cwd, Some(options))
        }
        None => {
            let (conn, welcome) =
                connect_or_start(socket, ClientKind::Attach, || start_daemon(session)).await?;
            (conn, welcome, current_dir(), None)
        }
    };
    let host = remote.as_ref().map(|r| r.host.clone()).unwrap_or_default();
    let on_host = match &remote {
        Some(_) => format!(" on {host}"),
        None => String::new(),
    };
    let opts = octo_tui::TuiOptions {
        cwd,
        notify,
        prefix: config.prefix,
        mouse: config.mouse,
        nerd_font: config.nerd_font,
        diff_highlight: config.diff_highlight,
        diff_split: config.diff_split,
        animations: config.animations,
        icons: config.icons,
        sidebar_order: config.sidebar_order,
        away_digest_min: config.away_digest_min,
        theme: config.theme,
        themes: config.themes,
        save_theme: Box::new(|name| {
            config::save_theme(&paths::config_path(), name).map_err(|e| format!("{e:#}"))
        }),
        load_themes: Box::new(|| {
            config::load(&paths::config_path())
                .map(|config| config.themes)
                .map_err(|e| format!("{e:#}"))
        }),
        sidebar_width: config.sidebar_width,
        save_sidebar_width: Box::new(|width| {
            config::save_sidebar_width(&paths::config_path(), width).map_err(|e| format!("{e:#}"))
        }),
        remote,
    };
    let exit = octo_tui::run(conn, welcome, opts).await?;
    match exit {
        octo_tui::Exit::Detached => println!("[detached from session `{session}`{on_host}]"),
        octo_tui::Exit::ServerClosed => {
            println!("[server for session `{session}`{on_host} exited]")
        }
        octo_tui::Exit::Refused(error) => return Err(remote_error(&host, error)),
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
        overlap_ignore: config
            .overlap_ignore
            .unwrap_or_else(octo_core::default_ignore),
        awake: config
            .awake
            .map(|awake| octo_server::AwakeConfig { grace: awake.grace }),
        push: config.push.map(|push| octo_server::PushConfig {
            url: push.url,
            token: push.token,
            delay: push.delay,
            actions: push.actions,
        }),
        update_cache: update_cache(
            config.update_check,
            std::env::var_os("OCTO_NO_UPDATE_CHECK"),
        ),
        // Always set, so the palette can turn the page on later.
        web: Some(octo_server::WebConfig {
            enabled: config.web.enabled,
            bind: config.web.bind,
            port: config.web.port,
            reply: config.web.reply,
            allow_lan_reply: config.web.allow_lan_reply,
            spawn: config.web.spawn,
            quick_replies: config.web.quick_replies,
            devices_path: paths::web_devices_path(session),
        }),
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

/// Where the daemon caches the release check, or `None` if the config file or
/// `OCTO_NO_UPDATE_CHECK` (any value) turns the check off.
fn update_cache(enabled: bool, no_check_env: Option<OsString>) -> Option<PathBuf> {
    (enabled && no_check_env.is_none()).then(paths::update_cache_path)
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

/// Adds `--issue` to what `octo new` asks for.
fn new_request(req: SpawnRequest, issue: Option<u64>) -> SpawnRequest {
    SpawnRequest {
        worktree: req.worktree || issue.is_some(),
        issue,
        ..req
    }
}

async fn new_pane(
    session: &str,
    socket: &Path,
    mut req: SpawnRequest,
    workspace: Option<&str>,
) -> Result<()> {
    let (mut conn, welcome) =
        connect_or_start(socket, ClientKind::Control, || start_daemon(session)).await?;
    if let Some(ws) = workspace {
        req.workspace = Some(find_workspace(&welcome.workspaces, ws)?);
    }
    match conn.request(&ClientMsg::Spawn(req)).await? {
        ServerMsg::Spawned { pane } => {
            println!("{pane}");
            Ok(())
        }
        ServerMsg::Error { message } => bail!(message),
        other => bail!("unexpected reply: {other:?}"),
    }
}

async fn list(socket: &Path, json: bool) -> Result<()> {
    let (_, welcome) = match connect(socket, ClientKind::Control).await {
        Err(ClientError::NotRunning) => {
            println!("{}", if json { "[]" } else { "no server running" });
            return Ok(());
        }
        other => other?,
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&welcome.panes)?);
        return Ok(());
    }
    println!(
        "{:<4} {:<16} {:<12} {:<9} {:<5} {:<12} {:<30} {:<5} COMMAND",
        "ID", "NAME", "WORKSPACE", "STATE", "FOR", "PR", "DOING", "TODO"
    );
    let workspace_name = |id| {
        welcome
            .workspaces
            .iter()
            .find(|w| w.id == id)
            .map_or_else(|| id.to_string(), |w| w.name.clone())
    };
    let now = octo_protocol::now_ms();
    for p in &welcome.panes {
        println!("{}", ls_row(p, &workspace_name(p.workspace), now));
    }
    Ok(())
}

/// One `octo ls` row. `DOING` is the pane's activity, cut to its column.
fn ls_row(p: &PaneInfo, workspace: &str, now: u64) -> String {
    const DOING: usize = 30;
    let doing = match &p.activity {
        Some(a) if a.text.chars().count() > DOING => {
            let mut s: String = a.text.chars().take(DOING - 1).collect();
            s.push('…');
            s
        }
        Some(a) => a.text.clone(),
        None => "-".to_owned(),
    };
    let todo = p.todos.as_ref().map_or_else(
        || "-".to_owned(),
        |t| octo_tui::todo_count(t).replace(' ', ""),
    );
    format!(
        "{:<4} {:<16} {:<12} {:<9} {:<5} {:<12} {:<30} {:<5} {}",
        p.id,
        p.name,
        workspace,
        p.state.label(),
        octo_tui::age_label(p.state_since, now),
        octo_tui::pr_label(p).unwrap_or_else(|| "-".to_owned()),
        doing,
        todo,
        p.command.join(" ")
    )
}

async fn workspace(session: &str, socket: &Path, cmd: WorkspaceCmd) -> Result<()> {
    if let WorkspaceCmd::Ls { json } = cmd {
        let (_, welcome) = match connect(socket, ClientKind::Control).await {
            Err(ClientError::NotRunning) => {
                println!("{}", if json { "[]" } else { "no server running" });
                return Ok(());
            }
            other => other?,
        };
        if json {
            println!("{}", serde_json::to_string_pretty(&welcome.workspaces)?);
            return Ok(());
        }
        println!("{:<4} {:<16} {:<6} CWD", "ID", "NAME", "PANES");
        for w in &welcome.workspaces {
            let panes = welcome.panes.iter().filter(|p| p.workspace == w.id).count();
            println!(
                "{:<4} {:<16} {:<6} {}",
                w.id,
                w.name,
                panes,
                w.cwd.as_deref().unwrap_or("-")
            );
        }
        return Ok(());
    }
    let (mut conn, welcome) =
        connect_or_start(socket, ClientKind::Control, || start_daemon(session)).await?;
    let msg = match cmd {
        WorkspaceCmd::New { name, cwd } => ClientMsg::CreateWorkspace { name, cwd },
        WorkspaceCmd::Rename { ws, name } => ClientMsg::RenameWorkspace {
            workspace: find_workspace(&welcome.workspaces, &ws)?,
            name,
        },
        WorkspaceCmd::Close { ws } => ClientMsg::CloseWorkspace {
            workspace: find_workspace(&welcome.workspaces, &ws)?,
        },
        WorkspaceCmd::Ls { .. } => return Ok(()),
    };
    match conn.request(&msg).await? {
        ServerMsg::WorkspaceCreated { workspace } => println!("{workspace}"),
        ServerMsg::Ok => {}
        ServerMsg::Error { message } => bail!(message),
        other => bail!("unexpected reply: {other:?}"),
    }
    Ok(())
}

/// Resolves a workspace id or an exact, unique name.
fn find_workspace(workspaces: &[WorkspaceInfo], target: &str) -> Result<WorkspaceId> {
    if let Ok(n) = target.parse::<u32>() {
        return workspaces
            .iter()
            .find(|w| w.id.0 == n)
            .map(|w| w.id)
            .with_context(|| format!("no workspace with id {n}"));
    }
    let mut matches = workspaces.iter().filter(|w| w.name == target);
    match (matches.next(), matches.next()) {
        (Some(w), None) => Ok(w.id),
        (Some(_), Some(_)) => bail!("several workspaces named {target:?}; use the id"),
        _ => bail!("no workspace named {target:?}"),
    }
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

/// How long after typed text its Enter goes. Codex takes an Enter that comes
/// within about 100 ms as a line break of a paste.
const ENTER_DELAY: Duration = Duration::from_millis(250);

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
        tokio::time::sleep(ENTER_DELAY).await;
        expect_ok(conn.request(&input(b"\r")).await?)?;
    }
    Ok(())
}

/// Queues `text` for a pane; the daemon sends it when the turn ends.
async fn queue(socket: &Path, target: &str, text: String) -> Result<()> {
    let (mut conn, welcome) = match connect(socket, ClientKind::Control).await {
        Err(ClientError::NotRunning) => bail!("no server running"),
        other => other?,
    };
    let pane = find_pane(&welcome.panes, target)?;
    expect_ok(conn.request(&ClientMsg::Queue { pane, text }).await?)
}

async fn rename(socket: &Path, target: &str, name: String) -> Result<()> {
    let (mut conn, welcome) = match connect(socket, ClientKind::Control).await {
        Err(ClientError::NotRunning) => bail!("no server running"),
        other => other?,
    };
    let pane = find_pane(&welcome.panes, target)?;
    expect_ok(conn.request(&ClientMsg::RenamePane { pane, name }).await?)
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
            workspace: octo_protocol::WorkspaceId(1),
            name: name.to_owned(),
            profile: "shell".into(),
            command: vec![],
            cwd: None,
            state: octo_protocol::AgentState::Idle,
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
            queued: Vec::new(),
            usage: None,
            touched: Vec::new(),
            changed_files: Vec::new(),
            issue: None,
            order: 0,
            pinned: false,
        }
    }

    #[test]
    fn new_from_an_issue_uses_a_worktree() {
        let cli = Cli::try_parse_from(["octo", "new", "claude", "--issue", "142", "-p", "note"]);
        assert!(matches!(
            cli.map(|c| c.command),
            Ok(Some(Cmd::New {
                issue: Some(142),
                ..
            }))
        ));
        let req = new_request(SpawnRequest::profile("claude"), Some(142));
        assert_eq!((req.issue, req.worktree), (Some(142), true));
        let req = new_request(SpawnRequest::profile("claude"), None);
        assert_eq!((req.issue, req.worktree), (None, false));
    }

    #[test]
    fn host_is_dropped_from_the_forwarded_arguments() {
        let forwarded = |line: &str| forwarded_args(line.split(' ').map(str::to_owned)).join(" ");
        assert_eq!(forwarded("--host box ls --json"), "ls --json");
        assert_eq!(forwarded("ls --host=box -s work"), "ls -s work");
        assert_eq!(
            forwarded("new --host box -- ssh --host other"),
            "new -- ssh --host other"
        );
    }

    #[test]
    fn host_is_refused_for_commands_that_only_run_here() {
        let allowed = |args: &[&str]| {
            let cli = Cli::try_parse_from(args).unwrap();
            assert_eq!(cli.host.as_deref(), Some("box"));
            allows_host(&cli.command.unwrap_or(Cmd::Attach))
        };
        assert!(allowed(&["octo", "--host", "box"]));
        assert!(allowed(&["octo", "kill-server", "--host=box"]));
        for command in ["server", "statusline", "proxy"] {
            assert!(!allowed(&["octo", command, "--host", "box"]), "{command}");
        }
        assert!(!allowed(&["octo", "--host", "box", "hook", "idle"]));
    }

    #[test]
    fn host_errors_name_the_host_and_the_fix() {
        let text = |e| remote_error("box", e).to_string();
        assert!(text(ClientError::RemoteMissing).contains("on box. Install it there with: cargo"));
        let mismatch = text(ClientError::Rejected(
            "protocol mismatch: client v9, server v8. Restart the server with `octo kill-server`."
                .to_owned(),
        ));
        assert!(mismatch.contains("client v9, server v8"), "{mismatch}");
        assert!(
            mismatch.contains("`octo --host box kill-server`"),
            "{mismatch}"
        );
        assert_eq!(
            text(ClientError::Ssh("Permission denied".to_owned())),
            "box: ssh failed: Permission denied"
        );
    }

    #[test]
    fn new_starts_in_the_given_directory_or_the_current_one() {
        assert_eq!(spawn_dir(None), current_dir());
        assert_eq!(spawn_dir(Some("/srv/app".into())), Some("/srv/app".into()));
        let relative = spawn_dir(Some("app".into())).unwrap();
        assert!(Path::new(&relative).is_absolute(), "{relative}");
    }

    #[test]
    fn update_cache_is_off_when_opted_out() {
        assert_eq!(update_cache(true, None), Some(paths::update_cache_path()));
        assert_eq!(update_cache(false, None), None);
        for value in ["1", "0", ""] {
            assert_eq!(update_cache(true, Some(value.into())), None, "{value:?}");
        }
    }

    #[test]
    fn ls_row_shows_the_activity_or_a_dash() {
        let mut p = pane(1, "claude");
        assert!(ls_row(&p, "main", 0).contains(" - "));
        p.activity = Some(octo_protocol::Activity {
            kind: octo_protocol::ActivityKind::Tool,
            text: "Edit src/main.rs".to_owned(),
        });
        assert!(ls_row(&p, "main", 0).contains("Edit src/main.rs"));
        p.activity.as_mut().unwrap().text = "x".repeat(50);
        let row = ls_row(&p, "main", 0);
        assert!(row.contains(&format!("{}…", "x".repeat(29))));
        assert!(!row.contains(&"x".repeat(30)));
    }

    #[test]
    fn ls_row_shows_the_todo_count() {
        let mut p = pane(1, "claude");
        p.todos = Some(octo_protocol::TodoProgress {
            done: 3,
            total: 5,
            current: None,
        });
        assert!(ls_row(&p, "main", 0).contains(" 3/5   "));
        p.todos.as_mut().unwrap().done = 5;
        assert!(ls_row(&p, "main", 0).contains(" ✓5/5  "));
    }

    #[test]
    fn ls_row_shows_the_pr_and_its_status() {
        let mut p = pane(1, "claude");
        p.pr = Some(octo_protocol::PullRequest {
            number: 7,
            url: "https://github.com/o/r/pull/7".to_owned(),
            branch: "work".to_owned(),
        });
        p.pr_status = Some(octo_protocol::PrStatus {
            state: octo_protocol::PrState::Merged,
            checks: octo_protocol::PrChecks::Passing,
            changes_requested: false,
            approved: true,
        });
        assert!(ls_row(&p, "main", 0).contains(" #7 merged "));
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
    fn find_workspace_by_id_or_unique_name() {
        let ws = |id, name: &str| WorkspaceInfo {
            id: WorkspaceId(id),
            name: name.to_owned(),
            cwd: None,
            order: id,
        };
        let all = [ws(1, "main"), ws(2, "api"), ws(3, "api")];
        assert_eq!(find_workspace(&all, "1").unwrap(), WorkspaceId(1));
        assert_eq!(find_workspace(&all, "main").unwrap(), WorkspaceId(1));
        let e = find_workspace(&all, "9").unwrap_err().to_string();
        assert!(e.contains("no workspace"), "{e}");
        let e = find_workspace(&all, "nope").unwrap_err().to_string();
        assert!(e.contains("no workspace"), "{e}");
        let e = find_workspace(&all, "api").unwrap_err().to_string();
        assert!(e.contains("several workspaces named"), "{e}");
    }

    #[test]
    fn last_lines_keeps_the_tail() {
        assert_eq!(last_lines("a\nb\nc", Some(2)), "b\nc");
        assert_eq!(last_lines("a\nb", Some(5)), "a\nb");
        assert_eq!(last_lines("a\nb", Some(0)), "");
        assert_eq!(last_lines("a\nb", None), "a\nb");
    }

    #[test]
    fn parse_until_lists_states() {
        assert_eq!(
            parse_until("waiting, IDLE").unwrap(),
            vec![WaitFor::Waiting, WaitFor::Idle]
        );
        assert!(parse_until("waiting,nope").is_err());
        assert!(parse_until("").is_err());
    }

    #[test]
    fn parse_timeout_units() {
        assert_eq!(parse_timeout("5").unwrap(), Duration::from_secs(5));
        assert_eq!(parse_timeout("5s").unwrap(), Duration::from_secs(5));
        assert_eq!(parse_timeout("2m").unwrap(), Duration::from_secs(120));
        assert_eq!(parse_timeout("1h").unwrap(), Duration::from_secs(3600));
        assert!(parse_timeout("").is_err());
        assert!(parse_timeout("m").is_err());
        assert!(parse_timeout("1d").is_err());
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
