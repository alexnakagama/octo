//! `octo hook <event>`: called by an agent's own hook system (ADR 0003).
//!
//! It must never break the agent: outside octo, or on any error, it exits
//! quietly and quickly.

use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::time::Duration;

use octo_client::connect;
use octo_protocol::{ClientKind, ClientMsg, ENV_PANE_ID, ENV_SOCKET, HookEvent, PaneId};

const TIMEOUT: Duration = Duration::from_secs(2);

/// Limits on reading the payload an agent pipes to its hooks.
const PAYLOAD_TIMEOUT: Duration = Duration::from_millis(200);
const PAYLOAD_MAX: u64 = 64 * 1024;

/// Maps an event name to a state. Accepts octo's own names and agent event
/// names in any case or separator style (`UserPromptSubmit`,
/// `user-prompt-submit`).
pub fn parse_event(name: &str) -> Option<HookEvent> {
    let norm: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    match norm.as_str() {
        "working" | "userpromptsubmit" | "pretooluse" | "posttooluse" => Some(HookEvent::Working),
        // A finished turn or a permission prompt both mean "your move".
        "waiting" | "notification" | "stop" | "agentturncomplete" => Some(HookEvent::Waiting),
        "idle" | "sessionstart" => Some(HookEvent::Idle),
        _ => None,
    }
}

/// The agent's conversation id, from the JSON payload of a Claude Code hook.
fn session_id(payload: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    let id = value.get("session_id")?.as_str()?;
    (!id.is_empty()).then(|| id.to_owned())
}

/// What was piped to us, if anything arrives in time.
async fn read_payload() -> Option<String> {
    if std::io::stdin().is_terminal() {
        return None;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    // A plain thread: unlike a runtime task, it doesn't delay our exit if
    // stdin is never closed.
    std::thread::Builder::new()
        .spawn(move || {
            let mut payload = String::new();
            let read = std::io::stdin()
                .take(PAYLOAD_MAX)
                .read_to_string(&mut payload);
            let _ = tx.send(read.ok().map(|_| payload));
        })
        .ok()?;
    tokio::time::timeout(PAYLOAD_TIMEOUT, rx).await.ok()?.ok()?
}

pub async fn run(event: &str) {
    let Some(event) = parse_event(event) else {
        eprintln!("octo hook: unknown event `{event}`");
        return;
    };
    let (Some(pane), Some(socket)) = (
        std::env::var(ENV_PANE_ID)
            .ok()
            .and_then(|s| s.parse::<PaneId>().ok()),
        std::env::var_os(ENV_SOCKET).map(PathBuf::from),
    ) else {
        return; // Not running inside octo.
    };
    let session = read_payload().await.as_deref().and_then(session_id);
    let send = async {
        let (mut conn, _) = connect(&socket, ClientKind::Control).await.ok()?;
        let hook = ClientMsg::Hook {
            pane,
            event,
            session,
        };
        conn.request(&hook).await.ok()
    };
    let _ = tokio::time::timeout(TIMEOUT, send).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_session_id_from_a_hook_payload() {
        let payload = r#"{"session_id":"abc-123","hook_event_name":"Stop"}"#;
        assert_eq!(session_id(payload).as_deref(), Some("abc-123"));
        for payload in [
            "",
            "not json",
            "{}",
            r#"{"session_id":7}"#,
            r#"{"session_id":""}"#,
        ] {
            assert_eq!(session_id(payload), None, "{payload}");
        }
    }

    #[test]
    fn parses_event_names() {
        assert_eq!(parse_event("UserPromptSubmit"), Some(HookEvent::Working));
        assert_eq!(parse_event("user-prompt-submit"), Some(HookEvent::Working));
        assert_eq!(parse_event("Stop"), Some(HookEvent::Waiting));
        assert_eq!(parse_event("notification"), Some(HookEvent::Waiting));
        assert_eq!(parse_event("idle"), Some(HookEvent::Idle));
        assert_eq!(parse_event("bogus"), None);
    }
}
