//! Notifications sent by the daemon while no client is attached.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use octo_protocol::{AgentState, PaneId, PaneInfo, PrStatus, PrTrouble};
use tokio::process::Command;

/// Minimum time between two notifications for the same pane.
const COOLDOWN: Duration = Duration::from_secs(10);

/// How long a notifier process may run before it is killed.
const TIMEOUT: Duration = Duration::from_secs(5);

const TITLE: &str = "octo";

/// How the daemon tells the user that a pane needs them.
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

/// Why a pane is being announced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    Waiting,
    Pr(PrTrouble),
}

/// The process that announces that `info` needs the user, if any.
pub(crate) fn command(notifier: &Notifier, info: &PaneInfo, reason: Reason) -> Option<Command> {
    let body = match reason {
        Reason::Waiting => match &info.activity {
            Some(activity) => format!("{}: {}", info.name, activity.text),
            None => format!("{} is waiting", info.name),
        },
        Reason::Pr(trouble) => {
            let what = match trouble {
                PrTrouble::ChecksFailed => "CI failed",
                PrTrouble::ChangesRequested => "changes requested",
            };
            let number = info.pr.as_ref()?.number;
            format!("{}: {what} on PR #{number}", info.name)
        }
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
    last: HashMap<PaneId, (AgentState, Option<PrStatus>)>,
    notified: HashMap<PaneId, Instant>,
}

impl Watcher {
    /// Records the pane's state. Returns why to announce it, if it just
    /// started waiting or its pull request just got into trouble and nobody
    /// is attached. Waiting is not announced again within [`COOLDOWN`].
    pub(crate) fn observe(
        &mut self,
        info: &PaneInfo,
        attached: usize,
        now: Instant,
    ) -> Option<Reason> {
        let previous = self.last.insert(info.id, (info.state, info.pr_status));
        if attached > 0 {
            return None;
        }
        let started_waiting = info.state.needs_attention()
            && !previous.is_some_and(|(state, _)| state.needs_attention());
        let cooling = self
            .notified
            .get(&info.id)
            .is_some_and(|&at| now.duration_since(at) < COOLDOWN);
        if started_waiting && !cooling {
            self.notified.insert(info.id, now);
            return Some(Reason::Waiting);
        }
        let before = previous.and_then(|(_, status)| status);
        let trouble = info.pr_status?.new_trouble(before.as_ref())?;
        Some(Reason::Pr(trouble))
    }

    pub(crate) fn forget(&mut self, pane: PaneId) {
        self.last.remove(&pane);
        self.notified.remove(&pane);
    }

    /// Takes the current states as known, without notifying about them.
    pub(crate) fn resync(&mut self, panes: &[PaneInfo]) {
        self.last = panes
            .iter()
            .map(|p| (p.id, (p.state, p.pr_status)))
            .collect();
        self.notified.retain(|id, _| self.last.contains_key(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use octo_protocol::{PrChecks, PrState, PullRequest};

    fn pane(state: AgentState) -> PaneInfo {
        PaneInfo {
            id: PaneId(1),
            workspace: octo_protocol::WorkspaceId(1),
            name: "claude".to_owned(),
            profile: "claude".into(),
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
    fn custom_command_gets_the_pane_in_its_env() {
        let notifier = Notifier::Command("true".to_owned());
        let cmd = command(&notifier, &pane(AgentState::Waiting), Reason::Waiting).unwrap();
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
        assert!(command(&Notifier::Off, &pane(AgentState::Waiting), Reason::Waiting).is_none());
    }

    #[test]
    fn body_carries_the_activity() {
        let mut info = pane(AgentState::Waiting);
        info.activity = Some(octo_protocol::Activity {
            kind: octo_protocol::ActivityKind::Permission,
            text: "Allow Bash: ls".to_owned(),
        });
        let notifier = Notifier::Command("true".to_owned());
        let cmd = command(&notifier, &info, Reason::Waiting).unwrap();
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
        assert_eq!(watcher.observe(&pane(AgentState::Working), 0, start), None);
        assert_eq!(
            watcher.observe(&pane(AgentState::Waiting), 0, start),
            Some(Reason::Waiting)
        );
        let later = start + COOLDOWN * 2;
        assert_eq!(watcher.observe(&pane(AgentState::Waiting), 0, later), None);
    }

    fn with_checks(state: AgentState, checks: PrChecks) -> PaneInfo {
        PaneInfo {
            pr: Some(PullRequest {
                number: 7,
                url: "https://github.com/o/r/pull/7".to_owned(),
                branch: "work".to_owned(),
            }),
            pr_status: Some(PrStatus {
                state: PrState::Open,
                checks,
                changes_requested: false,
                approved: false,
            }),
            ..pane(state)
        }
    }

    #[test]
    fn pr_trouble_is_announced_once_and_skips_the_cooldown() {
        let mut watcher = Watcher::default();
        let now = Instant::now();
        let failed = Some(Reason::Pr(PrTrouble::ChecksFailed));
        let waiting = with_checks(AgentState::Waiting, PrChecks::Pending);
        assert_eq!(watcher.observe(&waiting, 0, now), Some(Reason::Waiting));
        let failing = with_checks(AgentState::Waiting, PrChecks::Failing);
        assert_eq!(watcher.observe(&failing, 0, now), failed);
        assert_eq!(watcher.observe(&failing, 0, now), None);
    }

    #[test]
    fn pr_trouble_is_quiet_while_attached_or_after_a_resync() {
        let failing = with_checks(AgentState::Idle, PrChecks::Failing);
        let mut watcher = Watcher::default();
        let now = Instant::now();
        assert_eq!(watcher.observe(&failing, 1, now), None);
        assert_eq!(watcher.observe(&failing, 0, now), None);

        let mut watcher = Watcher::default();
        watcher.resync(std::slice::from_ref(&failing));
        assert_eq!(watcher.observe(&failing, 0, now), None);
    }

    #[test]
    fn pr_trouble_body_names_the_pull_request() {
        let notifier = Notifier::Command("true".to_owned());
        let info = with_checks(AgentState::Idle, PrChecks::Failing);
        for (trouble, expected) in [
            (PrTrouble::ChecksFailed, "claude: CI failed on PR #7"),
            (
                PrTrouble::ChangesRequested,
                "claude: changes requested on PR #7",
            ),
        ] {
            let cmd = command(&notifier, &info, Reason::Pr(trouble)).unwrap();
            let body = cmd
                .as_std()
                .get_envs()
                .find(|(k, _)| *k == "OCTO_NOTIFY_BODY")
                .and_then(|(_, v)| v?.to_str().map(str::to_owned));
            assert_eq!(body.as_deref(), Some(expected));
        }
    }

    #[test]
    fn attached_client_suppresses() {
        let mut watcher = Watcher::default();
        let now = Instant::now();
        assert_eq!(watcher.observe(&pane(AgentState::Waiting), 1, now), None);
        // Detaching later is not an edge.
        assert_eq!(watcher.observe(&pane(AgentState::Waiting), 0, now), None);
    }

    #[test]
    fn cooldown_limits_repeats() {
        let mut watcher = Watcher::default();
        let start = Instant::now();
        assert_eq!(
            watcher.observe(&pane(AgentState::Waiting), 0, start),
            Some(Reason::Waiting)
        );
        let soon = start + COOLDOWN / 2;
        assert_eq!(watcher.observe(&pane(AgentState::Working), 0, soon), None);
        assert_eq!(watcher.observe(&pane(AgentState::Waiting), 0, soon), None);
        let later = start + COOLDOWN;
        assert_eq!(watcher.observe(&pane(AgentState::Working), 0, later), None);
        assert_eq!(
            watcher.observe(&pane(AgentState::Waiting), 0, later),
            Some(Reason::Waiting)
        );
    }

    #[test]
    fn forget_drops_state_and_cooldown() {
        let mut watcher = Watcher::default();
        let now = Instant::now();
        assert_eq!(
            watcher.observe(&pane(AgentState::Waiting), 0, now),
            Some(Reason::Waiting)
        );
        watcher.forget(PaneId(1));
        assert_eq!(
            watcher.observe(&pane(AgentState::Waiting), 0, now),
            Some(Reason::Waiting)
        );
    }

    #[test]
    fn resync_is_quiet() {
        let mut watcher = Watcher::default();
        let now = Instant::now();
        watcher.resync(&[pane(AgentState::Waiting)]);
        assert_eq!(watcher.observe(&pane(AgentState::Waiting), 0, now), None);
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
