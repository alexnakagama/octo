//! `octo hook <event>`: called by an agent's own hook system (ADR 0003).
//!
//! It must never break the agent: outside octo, or on any error, it exits
//! quietly and quickly.

use std::path::PathBuf;
use std::time::Duration;

use octo_client::connect;
use octo_protocol::{ClientKind, ClientMsg, ENV_PANE_ID, ENV_SOCKET, HookEvent, PaneId};

const TIMEOUT: Duration = Duration::from_secs(2);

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
    let send = async {
        let (mut conn, _) = connect(&socket, ClientKind::Control).await.ok()?;
        conn.request(&ClientMsg::Hook { pane, event }).await.ok()
    };
    let _ = tokio::time::timeout(TIMEOUT, send).await;
}

#[cfg(test)]
mod tests {
    use super::*;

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
