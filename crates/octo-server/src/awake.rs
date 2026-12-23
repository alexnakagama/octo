//! Keeps the computer from sleeping on its own while agents work, so the phone
//! view stays reachable.

use std::io::{self, ErrorKind};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use octo_core::Engine;
use octo_protocol::{AgentState, PaneInfo};
use tokio::process::{Child, Command};
use tokio::time::{Instant, MissedTickBehavior};

/// How often the panes are looked at.
const POLL: Duration = Duration::from_secs(5);

/// How long to wait before replacing a helper that failed.
const RETRY: Duration = Duration::from_secs(60);

/// Runs for as long as the process whose pid is `$0`, so that a helper wrapping
/// it lets go of its lock even if the daemon is killed.
const WATCH: &str = r#"while kill -0 "$0" 2>/dev/null; do sleep 5; done"#;

/// Settings for staying awake.
#[derive(Debug, Clone)]
pub struct AwakeConfig {
    /// How long a pane that started waiting still keeps the computer awake.
    pub grace: Duration,
}

/// Whether any agent is working, or started waiting less than `grace` ago.
/// Shells don't count: a dev server's output would keep the computer awake
/// forever.
fn wants_awake(panes: &[PaneInfo], now_ms: u64, grace: Duration) -> bool {
    panes
        .iter()
        .filter(|pane| pane.profile != "shell")
        .any(|pane| match pane.state {
            AgentState::Working => true,
            AgentState::Waiting => {
                Duration::from_millis(now_ms.saturating_sub(pane.state_since)) < grace
            }
            AgentState::Starting | AgentState::Idle | AgentState::Exited { .. } => false,
        })
}

/// A command that blocks automatic sleep until the process `pid` is gone.
fn helper(program: &str, args: &[&str], pid: u32) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .args(["sh", "-c", WATCH])
        .arg(pid.to_string());
    cmd
}

/// The helpers to try on this desktop, the preferred one first.
#[cfg(not(target_os = "macos"))]
fn helpers(desktop: Option<&str>, pid: u32) -> Vec<Command> {
    const WHY: &str = "agents are working";

    let desktop = desktop.unwrap_or_default();
    let mut helpers = Vec::new();
    if desktop.contains("KDE") {
        helpers.push(helper("kde-inhibit", &["--power"], pid));
    } else if desktop.contains("GNOME") {
        let args = ["--inhibit", "suspend", "--reason", WHY];
        helpers.push(helper("gnome-session-inhibit", &args, pid));
    }
    // Only `idle`: blocking `sleep` would also block choosing Sleep by hand.
    let why = format!("--why={WHY}");
    let args = ["--what=idle", "--mode=block", "--who=octo", &why];
    helpers.push(helper("systemd-inhibit", &args, pid));
    helpers
}

/// The helpers to try on this desktop, the preferred one first.
#[cfg(target_os = "macos")]
fn helpers(_desktop: Option<&str>, pid: u32) -> Vec<Command> {
    vec![helper("caffeinate", &["-i"], pid)]
}

/// A running helper. Dropping it releases the lock.
struct Lock {
    child: Child,
}

impl Lock {
    /// Starts the first of `helpers` that is installed; `None` if none is.
    fn acquire(helpers: Vec<Command>) -> io::Result<Option<Lock>> {
        for mut cmd in helpers {
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                // A group of its own, so the wrapped shell is signalled too.
                .process_group(0);
            match cmd.spawn() {
                Ok(child) => {
                    let program = cmd.as_std().get_program();
                    tracing::info!("staying awake with {program:?}");
                    return Ok(Some(Lock { child }));
                }
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    /// The helper's status, if it stopped by itself.
    fn exited(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // No id once reaped, when the pid may belong to someone else. The
        // runtime reaps the child after it is dropped.
        let Some(pid) = self.child.id().and_then(|id| i32::try_from(id).ok()) else {
            return;
        };
        if let Err(e) = killpg(Pid::from_raw(pid), Signal::SIGTERM) {
            tracing::warn!("releasing the sleep lock failed: {e}");
        }
    }
}

/// Holds a lock against automatic sleep for as long as [`wants_awake`] says so.
/// Aborting the task releases it.
pub(crate) async fn stay_awake(engine: Engine, cfg: AwakeConfig) {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
    let mut interval = tokio::time::interval(POLL);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut lock: Option<Lock> = None;
    let mut retry_at: Option<Instant> = None;
    let mut warned = false;
    loop {
        interval.tick().await;
        let mut failure = lock
            .as_mut()
            .and_then(Lock::exited)
            .map(|status| format!("the sleep blocker stopped: {status}"));
        if failure.is_some() {
            lock = None;
        } else if !wants_awake(&engine.panes(), octo_protocol::now_ms(), cfg.grace) {
            if lock.take().is_some() {
                tracing::info!("no longer staying awake");
            }
        } else if lock.is_none() && retry_at.is_none_or(|at| Instant::now() >= at) {
            match Lock::acquire(helpers(desktop.as_deref(), std::process::id())) {
                Ok(Some(held)) => lock = Some(held),
                Ok(None) => {
                    tracing::warn!("cannot stay awake: no program to block sleep with");
                    return;
                }
                Err(e) => failure = Some(format!("cannot block sleep: {e}")),
            }
        }
        if let Some(failure) = failure {
            retry_at = Some(Instant::now() + RETRY);
            if !warned {
                tracing::warn!("{failure}");
                warned = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use octo_protocol::{PaneId, WorkspaceId};

    const GRACE: Duration = Duration::from_secs(60);

    fn pane(profile: &str, state: AgentState, state_since: u64) -> PaneInfo {
        PaneInfo {
            id: PaneId(1),
            workspace: WorkspaceId(1),
            name: profile.to_owned(),
            profile: profile.to_owned(),
            command: Vec::new(),
            cwd: None,
            state,
            title: None,
            branch: None,
            changes: None,
            base: None,
            overlaps: Vec::new(),
            pr: None,
            pr_status: None,
            restored: false,
            state_since,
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

    fn holds(state: AgentState, age: Duration) -> bool {
        let now = 1_000_000;
        let since = now - u64::try_from(age.as_millis()).unwrap();
        wants_awake(&[pane("claude", state, since)], now, GRACE)
    }

    #[test]
    fn working_holds_however_long() {
        assert!(holds(AgentState::Working, GRACE * 10));
    }

    #[test]
    fn waiting_holds_for_the_grace_only() {
        assert!(holds(AgentState::Waiting, Duration::ZERO));
        assert!(holds(AgentState::Waiting, GRACE - Duration::from_millis(1)));
        assert!(!holds(AgentState::Waiting, GRACE));
        let panes = [pane("claude", AgentState::Waiting, 5)];
        assert!(!wants_awake(&panes, 5, Duration::ZERO));
    }

    #[test]
    fn a_clock_that_went_back_still_holds() {
        let panes = [pane("claude", AgentState::Waiting, 2_000)];
        assert!(wants_awake(&panes, 1_000, GRACE));
    }

    #[test]
    fn other_states_and_shells_do_not_hold() {
        for state in [
            AgentState::Starting,
            AgentState::Idle,
            AgentState::Exited { code: Some(0) },
        ] {
            assert!(!holds(state, Duration::ZERO), "{state:?}");
        }
        let shell = pane("shell", AgentState::Working, 0);
        assert!(!wants_awake(std::slice::from_ref(&shell), 0, GRACE));
        let agent = pane("codex", AgentState::Working, 0);
        assert!(wants_awake(&[shell, agent], 0, GRACE));
        assert!(!wants_awake(&[], 0, GRACE));
    }

    fn lines(desktop: Option<&str>) -> Vec<Vec<String>> {
        helpers(desktop, 42)
            .iter()
            .map(|cmd| {
                let cmd = cmd.as_std();
                std::iter::once(cmd.get_program())
                    .chain(cmd.get_args())
                    .map(|part| part.to_string_lossy().into_owned())
                    .collect()
            })
            .collect()
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_desktop_picks_the_first_helper() {
        let programs = |desktop| {
            lines(desktop)
                .into_iter()
                .map(|line| line[0].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(programs(Some("KDE")), ["kde-inhibit", "systemd-inhibit"]);
        assert_eq!(
            programs(Some("ubuntu:GNOME")),
            ["gnome-session-inhibit", "systemd-inhibit"]
        );
        for desktop in [None, Some("sway")] {
            assert_eq!(programs(desktop), ["systemd-inhibit"], "{desktop:?}");
        }
    }

    #[tokio::test]
    async fn dropping_the_lock_ends_its_whole_group() {
        let missing = Command::new("octo-no-such-inhibitor");
        let mut sleeper = Command::new("sh");
        sleeper.args(["-c", "sleep 30 & wait"]);
        let lock = Lock::acquire(vec![missing, sleeper]).unwrap().unwrap();
        let group = Pid::from_raw(i32::try_from(lock.child.id().unwrap()).unwrap());
        // Time for the shell to start its `sleep`.
        tokio::time::sleep(Duration::from_millis(200)).await;

        drop(lock);
        tokio::time::timeout(Duration::from_secs(5), async {
            while killpg(group, None).is_ok() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("a process is left in the group");
    }

    #[test]
    fn no_installed_helper_is_not_an_error() {
        let missing = Command::new("octo-no-such-inhibitor");
        assert!(Lock::acquire(vec![missing]).unwrap().is_none());
    }

    #[test]
    fn every_helper_watches_the_daemon() {
        for line in lines(Some("KDE")) {
            assert_eq!(line[line.len() - 4..], ["sh", "-c", WATCH, "42"]);
            assert!(!line.iter().any(|part| part.contains("sleep:")));
            assert!(!line.iter().any(|part| part == "--what=sleep"));
        }
    }
}
