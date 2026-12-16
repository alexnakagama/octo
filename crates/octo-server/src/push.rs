//! Push notifications to a phone, through an ntfy topic.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use octo_core::{Engine, EngineEvent};
use octo_protocol::{AgentState, PaneId, PaneInfo, WebStatus};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;

use crate::web::lock;

/// Minimum time between two pushes sent for the same pane.
const COOLDOWN: Duration = Duration::from_secs(10);

/// How long one request to the ntfy server may take.
const TIMEOUT: Duration = Duration::from_secs(5);

/// Where and when to push that a pane is waiting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushConfig {
    /// The ntfy topic URL.
    pub url: String,
    /// Sent as a bearer token, for topics that need one.
    pub token: Option<String>,
    /// How long a pane must keep waiting before it is pushed.
    pub delay: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PushMsg {
    title: String,
    body: String,
    click: Option<String>,
}

/// The push announcing that `info` is waiting. Only the pane's name and state
/// leave the machine. `page` is the phone view's address, while it is served.
pub(crate) fn message(info: &PaneInfo, page: Option<&str>) -> PushMsg {
    // The title travels as a header, which can't hold control characters.
    let name: String = info.name.chars().filter(|c| !c.is_control()).collect();
    PushMsg {
        title: format!("{name} is waiting"),
        body: "waiting for you".to_owned(),
        click: page.map(|page| format!("{page}#pane={}", info.id)),
    }
}

/// Posts `msg` to the topic. Blocks for up to [`TIMEOUT`].
pub(crate) fn send(cfg: &PushConfig, msg: &PushMsg) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(concat!("octo/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut request = agent
        .post(&cfg.url)
        .header("Title", &msg.title)
        .header("Tags", "octopus");
    if let Some(click) = &msg.click {
        request = request.header("Click", click);
    }
    if let Some(token) = &cfg.token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let response = request
        .send(msg.body.as_str())
        .map_err(|error| error.to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("http status: {}", status.as_u16()));
    }
    Ok(())
}

/// Decides which pane updates may deserve a push. Unlike the desktop
/// notifier it ignores attached clients: the delay does that job.
#[derive(Debug, Default)]
pub(crate) struct PushWatcher {
    last: HashMap<PaneId, AgentState>,
}

impl PushWatcher {
    /// Records the pane's state. If it just started waiting, returns the
    /// `state_since` to check again once the delay has passed.
    pub(crate) fn observe(&mut self, info: &PaneInfo) -> Option<u64> {
        let previous = self.last.insert(info.id, info.state);
        if !info.state.needs_attention() || previous.is_some_and(AgentState::needs_attention) {
            return None;
        }
        Some(info.state_since)
    }

    pub(crate) fn forget(&mut self, pane: PaneId) {
        self.last.remove(&pane);
    }

    /// Takes the current states as known, without scheduling anything.
    pub(crate) fn resync(&mut self, panes: &[PaneInfo]) {
        self.last = panes.iter().map(|p| (p.id, p.state)).collect();
    }
}

/// When each pane was last pushed. Only a push that is sent starts the
/// cooldown, so a wait that ended before its delay doesn't silence the next.
#[derive(Debug, Default)]
struct Cooldown {
    sent: HashMap<PaneId, Instant>,
}

impl Cooldown {
    /// Takes the right to push for `pane` now, or returns how long to hold off.
    fn claim(&mut self, pane: PaneId, now: Instant) -> Result<(), Duration> {
        if let Some(&at) = self.sent.get(&pane) {
            let left = COOLDOWN.saturating_sub(now.duration_since(at));
            if !left.is_zero() {
                return Err(left);
            }
        }
        self.sent.insert(pane, now);
        Ok(())
    }
}

/// Whether pane `id` is still in the wait that began at `since`.
pub(crate) fn still_waiting(panes: &[PaneInfo], id: PaneId, since: u64) -> bool {
    panes
        .iter()
        .any(|p| p.id == id && p.state.needs_attention() && p.state_since == since)
}

/// Pushes a message for every pane that starts waiting and is still waiting
/// after the configured delay.
pub(crate) async fn push_when_waiting(
    engine: Engine,
    cfg: PushConfig,
    web: watch::Receiver<WebStatus>,
) {
    let mut events = engine.subscribe();
    let mut watcher = PushWatcher::default();
    let cooldown = Arc::new(Mutex::new(Cooldown::default()));
    loop {
        match events.recv().await {
            Ok(EngineEvent::PaneUpdated(info)) => {
                if let Some(since) = watcher.observe(&info) {
                    tokio::spawn(push_later(
                        engine.clone(),
                        cfg.clone(),
                        web.clone(),
                        cooldown.clone(),
                        info.id,
                        since,
                    ));
                }
            }
            // A new pane isn't waiting yet; this only records its state.
            Ok(EngineEvent::PaneAdded(info)) => {
                watcher.observe(&info);
            }
            Ok(EngineEvent::PaneRemoved(pane)) => {
                watcher.forget(pane);
                lock(&cooldown).sent.remove(&pane);
            }
            Ok(
                EngineEvent::Output { .. }
                | EngineEvent::Snapshot(_)
                | EngineEvent::WorkspaceAdded(_)
                | EngineEvent::WorkspaceUpdated(_)
                | EngineEvent::WorkspaceRemoved(_),
            ) => {}
            Err(RecvError::Lagged(n)) => {
                tracing::debug!("push watcher lagged by {n} events, resyncing");
                watcher.resync(&engine.panes());
            }
            Err(RecvError::Closed) => break,
        }
    }
}

async fn push_later(
    engine: Engine,
    cfg: PushConfig,
    web: watch::Receiver<WebStatus>,
    cooldown: Arc<Mutex<Cooldown>>,
    id: PaneId,
    since: u64,
) {
    tokio::time::sleep(cfg.delay).await;
    let info = loop {
        let panes = engine.panes();
        if !still_waiting(&panes, id, since) {
            return;
        }
        let claimed = lock(&cooldown).claim(id, Instant::now());
        match claimed {
            Ok(()) => match panes.into_iter().find(|p| p.id == id) {
                Some(info) => break info,
                None => return,
            },
            Err(left) => tokio::time::sleep(left).await,
        }
    };
    let msg = message(&info, web.borrow().url.as_deref());
    match tokio::task::spawn_blocking(move || send(&cfg, &msg)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!("push notification failed: {error}"),
        Err(error) => tracing::warn!("push notification task failed: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use octo_protocol::{Activity, ActivityKind, WorkspaceId};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn pane(state: AgentState) -> PaneInfo {
        PaneInfo {
            id: PaneId(1),
            workspace: WorkspaceId(1),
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
            activity: None,
            todos: None,
            subagents: Vec::new(),
            queued: Vec::new(),
        }
    }

    #[test]
    fn schedules_on_the_change_to_waiting_only() {
        let mut watcher = PushWatcher::default();
        assert_eq!(watcher.observe(&pane(AgentState::Working)), None);
        let mut info = pane(AgentState::Waiting);
        info.state_since = 42;
        assert_eq!(watcher.observe(&info), Some(42));
        assert_eq!(watcher.observe(&info), None);
    }

    #[test]
    fn every_new_wait_is_scheduled() {
        let mut watcher = PushWatcher::default();
        assert_eq!(watcher.observe(&pane(AgentState::Waiting)), Some(0));
        assert_eq!(watcher.observe(&pane(AgentState::Working)), None);
        assert_eq!(watcher.observe(&pane(AgentState::Waiting)), Some(0));
    }

    #[test]
    fn cooldown_counts_from_the_last_push() {
        let mut cooldown = Cooldown::default();
        let start = Instant::now();
        assert_eq!(cooldown.claim(PaneId(1), start), Ok(()));
        let soon = start + COOLDOWN / 4;
        assert_eq!(cooldown.claim(PaneId(1), soon), Err(COOLDOWN * 3 / 4));
        assert_eq!(cooldown.claim(PaneId(2), soon), Ok(()));
        // Being refused doesn't extend it.
        assert_eq!(cooldown.claim(PaneId(1), start + COOLDOWN), Ok(()));
    }

    #[test]
    fn forget_drops_the_state() {
        let mut watcher = PushWatcher::default();
        assert_eq!(watcher.observe(&pane(AgentState::Waiting)), Some(0));
        watcher.forget(PaneId(1));
        assert_eq!(watcher.observe(&pane(AgentState::Waiting)), Some(0));
    }

    #[test]
    fn resync_is_quiet() {
        let mut watcher = PushWatcher::default();
        watcher.resync(&[pane(AgentState::Waiting)]);
        assert_eq!(watcher.observe(&pane(AgentState::Waiting)), None);
    }

    #[test]
    fn still_waiting_needs_the_same_wait() {
        let waiting = [pane(AgentState::Waiting)];
        assert!(still_waiting(&waiting, PaneId(1), 0));
        assert!(!still_waiting(&waiting, PaneId(1), 1));
        assert!(!still_waiting(&waiting, PaneId(2), 0));
        assert!(!still_waiting(&[pane(AgentState::Working)], PaneId(1), 0));
    }

    #[test]
    fn message_has_no_activity_text() {
        let mut info = pane(AgentState::Waiting);
        info.activity = Some(Activity {
            kind: ActivityKind::Permission,
            text: "Allow Bash: cat secret".to_owned(),
        });
        let msg = message(&info, Some("http://host/"));
        assert_eq!(msg.title, "claude is waiting");
        assert_eq!(msg.body, "waiting for you");
        assert!(!format!("{msg:?}").contains("secret"));
    }

    #[test]
    fn click_only_with_a_page() {
        let info = pane(AgentState::Waiting);
        assert_eq!(message(&info, None).click, None);
        assert_eq!(
            message(&info, Some("http://host:7777/")).click.as_deref(),
            Some("http://host:7777/#pane=1")
        );
    }

    /// Serves one request with `status`; returns the URL and the raw request.
    fn serve(status: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/topic", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(TIMEOUT)).unwrap();
            let mut raw = Vec::new();
            let mut chunk = [0; 1024];
            while !raw.ends_with(b"waiting for you") {
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0, "request cut short");
                raw.extend_from_slice(&chunk[..n]);
            }
            write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            )
            .unwrap();
            String::from_utf8(raw).unwrap()
        });
        (url, handle)
    }

    fn config(url: String) -> PushConfig {
        PushConfig {
            url,
            token: Some("tk_abc".to_owned()),
            delay: Duration::ZERO,
        }
    }

    #[test]
    fn send_posts_the_message() {
        let (url, server) = serve("200 OK");
        let msg = message(&pane(AgentState::Waiting), Some("http://host/"));
        send(&config(url), &msg).unwrap();
        let raw = server.join().unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("POST /topic HTTP/1.1\r\n"), "{head}");
        let head = head.to_lowercase();
        for header in [
            "title: claude is waiting",
            "tags: octopus",
            "click: http://host/#pane=1",
            "authorization: bearer tk_abc",
        ] {
            assert!(head.lines().any(|line| line == header), "{header}: {head}");
        }
        assert_eq!(body, "waiting for you");
    }

    #[test]
    fn a_server_error_is_an_error() {
        let (url, server) = serve("500 Internal Server Error");
        let msg = message(&pane(AgentState::Waiting), None);
        assert!(send(&config(url), &msg).is_err());
        server.join().unwrap();
    }
}
