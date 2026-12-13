//! `octo hook <event>`: called by an agent's own hook system (ADR 0003).
//!
//! It must never break the agent: outside octo, or on any error, it exits
//! quietly and quickly.

use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::time::Duration;

use octo_client::connect;
use octo_protocol::{
    Activity, ActivityKind, ClientKind, ClientMsg, ENV_PANE_ID, ENV_SOCKET, HookEvent, PaneId,
    TodoItem, TodoOp, TodoStatus,
};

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

/// Longest activity text we send, in chars.
const ACTIVITY_MAX: usize = 80;

/// Cuts `s` to `max` chars (ending in `…` if cut) and turns newlines into spaces.
fn clip(s: &str, max: usize) -> String {
    let flat: String = s
        .trim()
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    if flat.chars().count() <= max {
        return flat;
    }
    let mut out: String = flat.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// A raw event name without case or separators.
fn normalize(event: &str) -> String {
    event
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// One line about what the agent is doing, from the raw event name and the
/// hook payload. Events that say nothing about activity give `None`.
fn activity(event: &str, payload: Option<&str>) -> Option<Activity> {
    let norm = normalize(event);
    let value: Option<serde_json::Value> = payload.and_then(|p| serde_json::from_str(p).ok());
    let str_field = |key: &str| value.as_ref()?.get(key)?.as_str();
    let make = |kind, text: &str| Activity {
        kind,
        text: clip(text, ACTIVITY_MAX),
    };
    match norm.as_str() {
        "pretooluse" => {
            let name = str_field("tool_name")?;
            let input = |key: &str| {
                value
                    .as_ref()?
                    .get("tool_input")?
                    .get(key)?
                    .as_str()
                    .filter(|s| !s.is_empty())
            };
            let text = match name {
                "Edit" | "Write" | "Read" => match input("file_path") {
                    Some(path) => format!("{name} {path}"),
                    None => name.to_owned(),
                },
                "Bash" => match input("command") {
                    Some(cmd) => format!("Bash: {cmd}"),
                    None => name.to_owned(),
                },
                _ => name.to_owned(),
            };
            Some(make(ActivityKind::Tool, &text))
        }
        "notification" => {
            let message = str_field("message").unwrap_or("Needs your attention");
            let permission = match str_field("notification_type") {
                Some(kind) => kind == "permission_prompt",
                None => message.to_lowercase().contains("permission"),
            };
            let kind = if permission {
                ActivityKind::Permission
            } else {
                ActivityKind::TurnDone
            };
            Some(make(kind, message))
        }
        "stop" | "agentturncomplete" => Some(make(ActivityKind::TurnDone, "Turn finished")),
        _ => None,
    }
}

/// The change a todo tool made to the agent's list, from the hook payload
/// sent after the tool succeeded.
fn todo_op(event: &str, payload: Option<&str>) -> Option<TodoOp> {
    if normalize(event) != "posttooluse" {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(payload?).ok()?;
    let input = value.get("tool_input")?;
    match value.get("tool_name")?.as_str()? {
        // A subagent's own list must not replace the main one.
        "TodoWrite" if value.get("agent_id").is_none() => {
            let items = input.get("todos")?.as_array()?;
            let items = items.iter().enumerate().filter_map(|(n, todo)| {
                Some(TodoItem {
                    id: n.to_string(),
                    text: todo_text(todo, "content")?,
                    status: todo_status(todo.get("status")?.as_str()?),
                })
            });
            Some(TodoOp::Replace(items.collect()))
        }
        // The new task's id is only in the response.
        "TaskCreate" => Some(TodoOp::Add(TodoItem {
            id: value
                .get("tool_response")?
                .get("task")?
                .get("id")?
                .as_str()?
                .to_owned(),
            text: todo_text(input, "subject")?,
            status: TodoStatus::Pending,
        })),
        "TaskUpdate" => {
            let id = input.get("taskId")?.as_str()?.to_owned();
            let status = input.get("status").and_then(|s| s.as_str());
            Some(match status {
                Some("deleted") => TodoOp::Remove { id },
                _ => TodoOp::Update {
                    id,
                    status: status.map(todo_status),
                    text: todo_text(input, "subject"),
                },
            })
        }
        _ => None,
    }
}

/// An item's `activeForm` if it has one, else its `fallback` field.
fn todo_text(item: &serde_json::Value, fallback: &str) -> Option<String> {
    ["activeForm", fallback]
        .iter()
        .filter_map(|key| item.get(key)?.as_str())
        .find(|s| !s.trim().is_empty())
        .map(|s| clip(s, ACTIVITY_MAX))
}

fn todo_status(status: &str) -> TodoStatus {
    match status {
        "in_progress" => TodoStatus::InProgress,
        "completed" => TodoStatus::Completed,
        _ => TodoStatus::Pending,
    }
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

pub async fn run(raw_event: &str) {
    let Some(event) = parse_event(raw_event) else {
        eprintln!("octo hook: unknown event `{raw_event}`");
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
    let payload = read_payload().await;
    let session = payload.as_deref().and_then(session_id);
    let activity = activity(raw_event, payload.as_deref());
    let todo = todo_op(raw_event, payload.as_deref());
    let send = async {
        let (mut conn, _) = connect(&socket, ClientKind::Control).await.ok()?;
        let hook = ClientMsg::Hook {
            pane,
            event,
            session,
            activity,
            todo,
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

    fn tool(text: &str) -> Option<Activity> {
        Some(Activity {
            kind: ActivityKind::Tool,
            text: text.into(),
        })
    }

    fn turn_done(text: &str) -> Option<Activity> {
        Some(Activity {
            kind: ActivityKind::TurnDone,
            text: text.into(),
        })
    }

    #[test]
    fn pre_tool_use_builds_a_tool_activity() {
        let edit = r#"{"tool_name":"Edit","tool_input":{"file_path":"src/pane.rs"}}"#;
        assert_eq!(activity("PreToolUse", Some(edit)), tool("Edit src/pane.rs"));
        let bash = r#"{"tool_name":"Bash","tool_input":{"command":"cargo test\n--all"}}"#;
        assert_eq!(
            activity("pre-tool-use", Some(bash)),
            tool("Bash: cargo test --all")
        );
        let other = r#"{"tool_name":"Grep","tool_input":{"pattern":"x"}}"#;
        assert_eq!(activity("PreToolUse", Some(other)), tool("Grep"));
        assert_eq!(activity("PreToolUse", None), None);
    }

    #[test]
    fn notifications_split_permission_from_the_rest() {
        let perm = r#"{"notification_type":"permission_prompt","message":"Claude needs your permission to use Bash"}"#;
        assert_eq!(
            activity("Notification", Some(perm)),
            Some(Activity {
                kind: ActivityKind::Permission,
                text: "Claude needs your permission to use Bash".into()
            })
        );
        let untyped = r#"{"message":"Claude needs your permission to use Edit"}"#;
        assert_eq!(
            activity("Notification", Some(untyped)).map(|a| a.kind),
            Some(ActivityKind::Permission)
        );
        let idle =
            r#"{"notification_type":"idle_prompt","message":"Claude is waiting for your input"}"#;
        assert_eq!(
            activity("Notification", Some(idle)),
            turn_done("Claude is waiting for your input")
        );
    }

    #[test]
    fn turn_end_and_other_events() {
        assert_eq!(activity("Stop", None), turn_done("Turn finished"));
        assert_eq!(
            activity("agent-turn-complete", None),
            turn_done("Turn finished")
        );
        assert_eq!(activity("working", None), None);
        assert_eq!(activity("PostToolUse", Some("{}")), None);
    }

    #[test]
    fn clip_cuts_on_a_char_boundary() {
        let long = "é".repeat(200);
        let out = clip(&long, 80);
        assert_eq!(out.chars().count(), 80);
        assert!(out.ends_with('…'));
        assert_eq!(clip("a\nb", 80), "a b");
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

    const TODO_WRITE: &str = include_str!("../tests/fixtures/todo/todowrite.json");
    const TASK_CREATE: &str = include_str!("../tests/fixtures/todo/taskcreate.json");
    const TASK_UPDATE: &str = include_str!("../tests/fixtures/todo/taskupdate.json");
    const TASK_DELETED: &str = include_str!("../tests/fixtures/todo/taskupdate_deleted.json");

    fn item(id: &str, text: &str, status: TodoStatus) -> TodoItem {
        TodoItem {
            id: id.into(),
            text: text.into(),
            status,
        }
    }

    #[test]
    fn todo_op_reads_the_captured_payloads() {
        let op = |payload| todo_op("PostToolUse", Some(payload));
        assert_eq!(
            op(TODO_WRITE),
            Some(TodoOp::Replace(vec![
                item("0", "Reading code", TodoStatus::Completed),
                item("1", "Writing tests", TodoStatus::InProgress),
                item("2", "Running checks", TodoStatus::Pending),
            ]))
        );
        assert_eq!(
            op(TASK_CREATE),
            Some(TodoOp::Add(item("1", "Reading code", TodoStatus::Pending)))
        );
        assert_eq!(
            op(TASK_UPDATE),
            Some(TodoOp::Update {
                id: "1".into(),
                status: Some(TodoStatus::InProgress),
                text: None,
            })
        );
        assert_eq!(op(TASK_DELETED), Some(TodoOp::Remove { id: "3".into() }));
    }

    #[test]
    fn todo_op_handles_odd_payloads() {
        let op = |payload| todo_op("post-tool-use", Some(payload));
        let renamed = r#"{"tool_name":"TaskUpdate","tool_input":{"taskId":"2","subject":"Ship"}}"#;
        assert_eq!(
            op(renamed),
            Some(TodoOp::Update {
                id: "2".into(),
                status: None,
                text: Some("Ship".into()),
            })
        );
        let unknown = r#"{"tool_name":"TodoWrite","tool_input":{"todos":[{"content":"x","status":"blocked"}]}}"#;
        assert_eq!(
            op(unknown),
            Some(TodoOp::Replace(vec![item("0", "x", TodoStatus::Pending)]))
        );
        let subagent = r#"{"agent_id":"a1","tool_name":"TodoWrite","tool_input":{"todos":[]}}"#;
        assert_eq!(op(subagent), None);
        assert_eq!(op(r#"{"tool_name":"Bash","tool_input":{}}"#), None);
        assert_eq!(op("not json"), None);
        assert_eq!(todo_op("PreToolUse", Some(TASK_CREATE)), None);
    }
}
