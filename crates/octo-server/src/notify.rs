//! Notifications sent by the daemon while no client is attached.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use octo_protocol::{AgentState, PaneId, PaneInfo};
use tokio::process::Command;

/// Minimum time between two notifications for the same pane.
const COOLDOWN: Duration = Duration::from_secs(10);

/// How long a notifier process may run before it is killed.
const TIMEOUT: Duration = Duration::from_secs(5);

const TITLE: &str = "octo";

/// How the daemon tells the user that a pane is waiting.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Notifier {
    Off,
    /// The platform's desktop notifier.
    #[default]
    Desktop,
    /// A shell command, run with `sh -c`.
    Command(String),
}

impl Notifier {
    /// Parses the value of `OCTO_NOTIFY_CMD`.
    pub fn from_env(value: Option<&str>) -> Notifier {
        match value {
            None => Notifier::Desktop,
            Some(v) if v.trim().is_empty() => Notifier::Desktop,
            Some(v)
                if ["off", "0", "false"]
                    .iter()
                    .any(|off| v.eq_ignore_ascii_case(off)) =>
            {
                Notifier::Off
            }
            Some(v) => Notifier::Command(v.to_owned()),
        }
    }
}

/// The process that announces that `info` is waiting, if any.
pub(crate) fn command(notifier: &Notifier, info: &PaneInfo) -> Option<Command> {
    let body = match &info.activity {
        Some(activity) => format!("{}: {}", info.name, activity.text),
        None => format!("{} is waiting", info.name),
    };
    match notifier {
        Notifier::Off => None,
        Notifier::Desktop => Some(desktop(&body)),
        Notifier::Command(script) => {
            let mut cmd = Command::new("sh");
            cmd.arg("-c")
                .arg(script)
                .env("OCTO_NOTIFY_PANE", info.id.to_string())
                .env("OCTO_NOTIFY_NAME", &info.name)
                .env("OCTO_NOTIFY_STATE", info.state.label())
                .env("OCTO_NOTIFY_TITLE", TITLE)
                .env("OCTO_NOTIFY_BODY", body);
            Some(cmd)
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn desktop(body: &str) -> Command {
    let mut cmd = Command::new("notify-send");
    cmd.args([TITLE, body]);
    cmd
}

#[cfg(target_os = "macos")]
fn desktop(body: &str) -> Command {
    // The text is passed as arguments, so nothing needs quoting.
    let mut cmd = Command::new("osascript");
    cmd.args([
        "-e",
        "on run argv",
        "-e",
        "display notification (item 2 of argv) with title (item 1 of argv)",
        "-e",
        "end run",
        TITLE,
        body,
    ]);
    cmd
}

/// Runs a notifier to completion. Failures are only logged.
pub(crate) async fn fire(mut cmd: Command) {
    static MISSING_LOGGED: AtomicBool = AtomicBool::new(false);

    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(TIMEOUT, cmd.status()).await {
        Ok(Ok(status)) if status.success() => {}
        Ok(Ok(status)) => tracing::warn!("notifier failed: {status}"),
        Ok(Err(e)) if e.kind() == ErrorKind::NotFound => {
            if !MISSING_LOGGED.swap(true, Ordering::Relaxed) {
                let program = cmd.as_std().get_program();
                tracing::warn!("notifier {program:?} not found: {e}");
            }
        }
        Ok(Err(e)) => tracing::warn!("running the notifier failed: {e}"),
        Err(_) => tracing::warn!("notifier timed out after {TIMEOUT:?}"),
    }
}

/// Decides which pane updates deserve a notification.
#[derive(Debug, Default)]
pub(crate) struct Watcher {
    last: HashMap<PaneId, AgentState>,
    notified: HashMap<PaneId, Instant>,
}

impl Watcher {
    /// Records the pane's state. True if it just started waiting, nobody is
    /// attached and the pane wasn't notified recently.
    pub(crate) fn observe(&mut self, info: &PaneInfo, attached: usize, now: Instant) -> bool {
        let previous = self.last.insert(info.id, info.state);
        let started_waiting =
            info.state.needs_attention() && !previous.is_some_and(AgentState::needs_attention);
        if !started_waiting || attached > 0 {
            return false;
        }
        if self
            .notified
            .get(&info.id)
            .is_some_and(|&at| now.duration_since(at) < COOLDOWN)
        {
            return false;
        }
        self.notified.insert(info.id, now);
        true
    }

    pub(crate) fn forget(&mut self, pane: PaneId) {
        self.last.remove(&pane);
        self.notified.remove(&pane);
    }

    /// Takes the current states as known, without notifying about them.
    pub(crate) fn resync(&mut self, panes: &[PaneInfo]) {
        self.last = panes.iter().map(|p| (p.id, p.state)).collect();
        self.notified.retain(|id, _| self.last.contains_key(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(state: AgentState) -> PaneInfo {
        PaneInfo {
            id: PaneId(1),
            workspace: octo_protocol::WorkspaceId(1),
            name: "claude".to_owned(),
            command: Vec::new(),
            cwd: None,
            state,
            title: None,
            branch: None,
            changes: None,
            base: None,
            pr: None,
            restored: false,
            state_since: 0,
            activity: None,
        }
    }

    #[test]
    fn custom_command_gets_the_pane_in_its_env() {
        let notifier = Notifier::Command("true".to_owned());
        let cmd = command(&notifier, &pane(AgentState::Waiting)).unwrap();
        let cmd = cmd.as_std();
        assert_eq!(cmd.get_program(), "sh");
        let env: HashMap<_, _> = cmd
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?)))
            .collect();
        assert_eq!(env["OCTO_NOTIFY_PANE"], "1");
        assert_eq!(env["OCTO_NOTIFY_NAME"], "claude");
        assert_eq!(env["OCTO_NOTIFY_STATE"], "waiting");
        assert_eq!(env["OCTO_NOTIFY_TITLE"], "octo");
        assert_eq!(env["OCTO_NOTIFY_BODY"], "claude is waiting");
        assert!(command(&Notifier::Off, &pane(AgentState::Waiting)).is_none());
    }

    #[test]
    fn body_carries_the_activity() {
        let mut info = pane(AgentState::Waiting);
        info.activity = Some(octo_protocol::Activity {
            kind: octo_protocol::ActivityKind::Permission,
            text: "Allow Bash: ls".to_owned(),
        });
        let notifier = Notifier::Command("true".to_owned());
        let cmd = command(&notifier, &info).unwrap();
        let body = cmd
            .as_std()
            .get_envs()
            .find(|(k, _)| *k == "OCTO_NOTIFY_BODY")
            .and_then(|(_, v)| v?.to_str().map(str::to_owned));
        assert_eq!(body.as_deref(), Some("claude: Allow Bash: ls"));
    }

    #[test]
    fn notifies_on_the_change_to_waiting_only() {
        let mut watcher = Watcher::default();
        let start = Instant::now();
        assert!(!watcher.observe(&pane(AgentState::Working), 0, start));
        assert!(watcher.observe(&pane(AgentState::Waiting), 0, start));
        let later = start + COOLDOWN * 2;
        assert!(!watcher.observe(&pane(AgentState::Waiting), 0, later));
    }

    #[test]
    fn attached_client_suppresses() {
        let mut watcher = Watcher::default();
        let now = Instant::now();
        assert!(!watcher.observe(&pane(AgentState::Waiting), 1, now));
        // Detaching later is not an edge.
        assert!(!watcher.observe(&pane(AgentState::Waiting), 0, now));
    }

    #[test]
    fn cooldown_limits_repeats() {
        let mut watcher = Watcher::default();
        let start = Instant::now();
        assert!(watcher.observe(&pane(AgentState::Waiting), 0, start));
        let soon = start + COOLDOWN / 2;
        assert!(!watcher.observe(&pane(AgentState::Working), 0, soon));
        assert!(!watcher.observe(&pane(AgentState::Waiting), 0, soon));
        let later = start + COOLDOWN;
        assert!(!watcher.observe(&pane(AgentState::Working), 0, later));
        assert!(watcher.observe(&pane(AgentState::Waiting), 0, later));
    }

    #[test]
    fn forget_drops_state_and_cooldown() {
        let mut watcher = Watcher::default();
        let now = Instant::now();
        assert!(watcher.observe(&pane(AgentState::Waiting), 0, now));
        watcher.forget(PaneId(1));
        assert!(watcher.observe(&pane(AgentState::Waiting), 0, now));
    }

    #[test]
    fn resync_is_quiet() {
        let mut watcher = Watcher::default();
        let now = Instant::now();
        watcher.resync(&[pane(AgentState::Waiting)]);
        assert!(!watcher.observe(&pane(AgentState::Waiting), 0, now));
    }

    #[test]
    fn unset_or_blank_means_desktop() {
        for value in [None, Some(""), Some("  \t")] {
            assert_eq!(Notifier::from_env(value), Notifier::Desktop, "{value:?}");
        }
        assert_eq!(Notifier::default(), Notifier::Desktop);
    }

    #[test]
    fn off_values_disable_in_any_case() {
        for value in ["off", "OFF", "0", "false", "False"] {
            assert_eq!(Notifier::from_env(Some(value)), Notifier::Off, "{value}");
        }
    }

    #[test]
    fn anything_else_is_a_command() {
        assert_eq!(
            Notifier::from_env(Some("say hi")),
            Notifier::Command("say hi".to_owned())
        );
    }
}
