//! `octo hook <event>`: called by an agent's own hook system (ADR 0003).
//!
//! It must never break the agent: outside octo, or on any error, it exits
//! quietly and quickly.

use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use octo_client::connect;
use octo_protocol::{
    Activity, ActivityKind, ClientKind, ClientMsg, ENV_PANE_ID, ENV_SOCKET, HookEvent, PaneId,
    SubagentOp, TodoItem, TodoOp, TodoStatus,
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
        "waiting" | "notification" | "permissionrequest" | "stop" | "interrupt"
        | "agentturncomplete" => Some(HookEvent::Waiting),
        "idle" | "sessionstart" => Some(HookEvent::Idle),
        _ => None,
    }
}

/// The agent's conversation id, from the JSON payload of a Claude Code hook
/// (`session_id`) or a Codex `notify` (`thread-id`).
fn session_id(payload: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    let id = value
        .get("session_id")
        .or_else(|| value.get("thread-id"))?
        .as_str()?;
    (!id.is_empty()).then(|| id.to_owned())
}

/// The last argument if it is a JSON object: how Codex passes its payload.
fn payload_arg(args: &[String]) -> Option<&str> {
    let last = args.last()?;
    let value: serde_json::Value = serde_json::from_str(last).ok()?;
    value.is_object().then_some(last.as_str())
}

/// The Codex thread a payload is about, if it is a Codex payload: `thread-id`
/// from `notify`, or `session_id` from a hook, told from Claude's by its
/// `turn_id`.
fn thread_id(payload: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    let id = value.get("thread-id").or_else(|| {
        value.get("turn_id")?;
        value.get("session_id")
    })?;
    Some(id.as_str()?.to_owned())
}

/// Whether a payload comes from a Codex sub-agent's own hooks. They run with
/// the parent's `session_id` and pane, so only `agent_id` tells them apart.
fn from_codex_subagent(payload: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(payload)
        .is_ok_and(|v| v.get("turn_id").is_some() && v.get("agent_id").is_some())
}

/// Where the agent logs this conversation, token usage included. A Codex
/// sub-agent's payload names the child's own log, so it gives `None`.
fn transcript(payload: &str) -> Option<String> {
    if from_codex_subagent(payload) {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    let path = value.get("transcript_path")?.as_str()?;
    (!path.is_empty()).then(|| path.to_owned())
}

/// Where Codex saves its conversations.
fn codex_sessions_dir() -> Option<PathBuf> {
    let set = |key| std::env::var_os(key).filter(|v| !v.is_empty());
    let home = set("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|h| PathBuf::from(h).join(".codex")))?;
    Some(home.join("sessions"))
}

/// Whether Codex saved a conversation for `thread` somewhere under `dir`.
/// It also notifies for its own title-generation turn, whose thread is never
/// saved and can't be resumed.
fn has_rollout(dir: &Path, thread: &str) -> bool {
    let suffix = format!("-{thread}.jsonl");
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                dirs.push(entry.path());
            } else if entry.file_name().to_string_lossy().ends_with(&suffix) {
                return true;
            }
        }
    }
    false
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
                "Task" | "Agent" => match input("description") {
                    Some(description) => format!("Agent: {description}"),
                    None => name.to_owned(),
                },
                _ => name.to_owned(),
            };
            Some(make(ActivityKind::Tool, &text))
        }
        "notification" => {
            let message = str_field("message").unwrap_or("Needs your attention");
            let kind = match str_field("notification_type") {
                Some("permission_prompt") => ActivityKind::Permission,
                Some("elicitation_dialog") => ActivityKind::Question,
                None if message.to_lowercase().contains("permission") => ActivityKind::Permission,
                _ => ActivityKind::TurnDone,
            };
            Some(make(kind, message))
        }
        // Codex's approval dialog.
        "permissionrequest" => {
            let input = |key: &str| {
                value
                    .as_ref()?
                    .get("tool_input")?
                    .get(key)?
                    .as_str()
                    .filter(|s| !s.is_empty())
            };
            let text = input("command")
                .or_else(|| input("description"))
                .or_else(|| str_field("tool_name"))
                .unwrap_or("Needs your approval");
            Some(make(ActivityKind::Permission, text))
        }
        "interrupt" => Some(make(ActivityKind::TurnDone, "Turn interrupted")),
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
        // Codex's plan tool always sends the whole list.
        "update_plan" if value.get("agent_id").is_none() => {
            let items = input.get("plan")?.as_array()?;
            let items = items.iter().enumerate().filter_map(|(n, step)| {
                Some(TodoItem {
                    id: n.to_string(),
                    text: todo_text(step, "step")?,
                    status: todo_status(step.get("status")?.as_str()?),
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

/// The file an edit tool is about to change, from the hook payload.
fn touched_file(event: &str, payload: Option<&str>) -> Option<String> {
    if normalize(event) != "pretooluse" {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(payload?).ok()?;
    let key = match value.get("tool_name")?.as_str()? {
        "Edit" | "Write" | "MultiEdit" => "file_path",
        "NotebookEdit" => "notebook_path",
        _ => return None,
    };
    let path = value.get("tool_input")?.get(key)?.as_str()?;
    (!path.is_empty()).then(|| path.to_owned())
}

/// The change to the agent's running sub-agents, from the hook payload.
/// A background sub-agent outlives its tool call and its turn, so its end is
/// reported by `SubagentStop`, or by missing from a `Stop`'s task list.
///
/// Codex reports its agents with `SubagentStart` and `SubagentStop`. Its `Stop`
/// lists no tasks, and stopping a running agent sends no `SubagentStop`, so
/// `close_agent` ends one too.
fn subagent_op(event: &str, payload: Option<&str>) -> Option<SubagentOp> {
    let value: serde_json::Value = serde_json::from_str(payload?).ok()?;
    let text = |v: &serde_json::Value, key: &str| {
        v.get(key)?
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let norm = normalize(event);
    let codex = value.get("turn_id").is_some();
    match norm.as_str() {
        "subagentstart" if codex => Some(SubagentOp::Start {
            id: text(&value, "agent_id")?,
            kind: clip(
                &text(&value, "agent_type").unwrap_or_else(|| "agent".to_owned()),
                ACTIVITY_MAX,
            ),
            text: String::new(),
        }),
        // v2's `interrupt_agent` names a task, which no agent id matches.
        "posttooluse" if codex && value.get("tool_name")?.as_str()?.ends_with("close_agent") => {
            Some(SubagentOp::Stop {
                id: text(value.get("tool_input")?, "target")?,
            })
        }
        "subagentstop" => Some(SubagentOp::Stop {
            id: text(&value, "agent_id")?,
        }),
        // Without a task list there's nothing to retain by.
        "stop" if !codex => {
            let tasks = value.get("background_tasks").and_then(|t| t.as_array());
            let ids = tasks
                .into_iter()
                .flatten()
                .filter(|t| {
                    text(t, "type").as_deref() == Some("subagent")
                        && text(t, "status").as_deref() == Some("running")
                })
                .filter_map(|t| text(t, "id"));
            Some(SubagentOp::Retain { ids: ids.collect() })
        }
        "pretooluse" | "posttooluse" => {
            // Sub-agents started by a sub-agent aren't listed.
            if value.get("agent_id").is_some()
                || !matches!(value.get("tool_name")?.as_str()?, "Task" | "Agent")
            {
                return None;
            }
            let id = text(&value, "tool_use_id")?;
            if norm == "pretooluse" {
                let input = value.get("tool_input")?;
                let kind = text(input, "subagent_type").unwrap_or_else(|| "agent".to_owned());
                return Some(SubagentOp::Start {
                    id,
                    kind: clip(&kind, ACTIVITY_MAX),
                    text: clip(
                        &text(input, "description").unwrap_or_default(),
                        ACTIVITY_MAX,
                    ),
                });
            }
            let response = value.get("tool_response");
            let background = response.and_then(|r| {
                (text(r, "status")? == "async_launched").then(|| text(r, "agentId"))?
            });
            Some(match background {
                Some(to) => SubagentOp::Rename { id, to },
                None => SubagentOp::Stop { id },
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

/// The state a hook call reports. Claude Code's reminder that it has been idle
/// for a while isn't a new reason to wait.
fn hook_event(event: &str, payload: Option<&str>) -> Option<HookEvent> {
    if normalize(event) == "notification"
        && let Some(payload) = payload
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(payload)
        && value.get("notification_type").and_then(|t| t.as_str()) == Some("idle_prompt")
    {
        return Some(HookEvent::Reminder);
    }
    parse_event(event)
}

/// The report for one hook call. A Codex sub-agent's hooks say nothing about
/// its parent's state, except that its approval dialog opens in the parent's
/// TUI.
fn message(pane: PaneId, raw_event: &str, payload: Option<&str>) -> ClientMsg {
    let child = payload.is_some_and(from_codex_subagent);
    let own = !child || normalize(raw_event) == "permissionrequest";
    ClientMsg::Hook {
        pane,
        event: hook_event(raw_event, payload).filter(|_| own),
        session: payload.filter(|_| !child).and_then(session_id),
        activity: activity(raw_event, payload).filter(|_| own),
        todo: todo_op(raw_event, payload).filter(|_| !child),
        subagent: subagent_op(raw_event, payload),
        transcript: payload.and_then(transcript),
        file: touched_file(raw_event, payload).filter(|_| own),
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

pub async fn run(raw_event: &str, args: &[String]) {
    // The sub-agent events say nothing about the pane's own state.
    let subagent = matches!(
        normalize(raw_event).as_str(),
        "subagentstart" | "subagentstop"
    );
    if parse_event(raw_event).is_none() && !subagent {
        eprintln!("octo hook: unknown event `{raw_event}`");
        return;
    }
    let (Some(pane), Some(socket)) = (
        std::env::var(ENV_PANE_ID)
            .ok()
            .and_then(|s| s.parse::<PaneId>().ok()),
        std::env::var_os(ENV_SOCKET).map(PathBuf::from),
    ) else {
        return; // Not running inside octo.
    };
    let payload = match payload_arg(args) {
        Some(payload) => Some(payload.to_owned()),
        None => read_payload().await,
    };
    if let Some(thread) = payload.as_deref().and_then(thread_id)
        && !codex_sessions_dir().is_some_and(|dir| has_rollout(&dir, &thread))
    {
        return;
    }
    let hook = message(pane, raw_event, payload.as_deref());
    let send = async {
        let (mut conn, _) = connect(&socket, ClientKind::Control).await.ok()?;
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

    /// The keys Codex 0.177.4 passes to `notify`.
    const CODEX_NOTIFY: &str = r#"{"type":"agent-turn-complete",
        "thread-id":"019b2f4e-7c1a-7d32-9a41-5e0c8f1b2a63","turn-id":"1","cwd":"/repo",
        "client":"codex-tui","input-messages":["hi"],"last-assistant-message":"hello"}"#;

    #[test]
    fn reads_the_payload_codex_passes_as_an_argument() {
        let args = ["extra".to_owned(), CODEX_NOTIFY.to_owned()];
        assert_eq!(payload_arg(&args), Some(CODEX_NOTIFY));
        let id = "019b2f4e-7c1a-7d32-9a41-5e0c8f1b2a63";
        assert_eq!(session_id(CODEX_NOTIFY).as_deref(), Some(id));
        assert_eq!(thread_id(CODEX_NOTIFY).as_deref(), Some(id));
        for arg in ["", "x", "7", "[1]", "{"] {
            assert_eq!(payload_arg(&[arg.to_owned()]), None, "{arg}");
        }
        assert_eq!(payload_arg(&[]), None);
    }

    #[test]
    fn maps_codex_hook_events_and_payloads() {
        for (event, want) in [
            ("SessionStart", HookEvent::Idle),
            ("UserPromptSubmit", HookEvent::Working),
            ("PreToolUse", HookEvent::Working),
            ("PermissionRequest", HookEvent::Waiting),
            ("PostToolUse", HookEvent::Working),
            ("Interrupt", HookEvent::Waiting),
            ("Stop", HookEvent::Waiting),
        ] {
            assert_eq!(parse_event(event), Some(want), "{event}");
        }
        let request = r#"{"session_id":"abc","turn_id":"1","tool_name":"Bash",
            "tool_input":{"command":"rm -r build","description":"clean up"}}"#;
        assert_eq!(
            activity("PermissionRequest", Some(request)),
            Some(Activity {
                kind: ActivityKind::Permission,
                text: "rm -r build".into()
            })
        );
        assert_eq!(
            activity("PermissionRequest", None).map(|a| a.kind),
            Some(ActivityKind::Permission)
        );
        // Checked against the saved threads, like a `notify` payload.
        assert_eq!(thread_id(request).as_deref(), Some("abc"));
        assert_eq!(thread_id(r#"{"session_id":"abc"}"#), None);
    }

    #[test]
    fn a_codex_subagents_hooks_leave_the_parent_alone() {
        for (event, payload) in [
            (
                "PreToolUse",
                include_str!("../tests/fixtures/codex/child_pre_tool_use.json"),
            ),
            (
                "PostToolUse",
                include_str!("../tests/fixtures/codex/child_post_tool_use.json"),
            ),
            (
                "PostToolUse",
                include_str!("../tests/fixtures/codex/child_post_update_plan.json"),
            ),
            (
                "UserPromptSubmit",
                include_str!("../tests/fixtures/codex/child_user_prompt_submit_v1.json"),
            ),
        ] {
            let ClientMsg::Hook {
                event,
                session,
                activity,
                todo,
                subagent,
                ..
            } = message(PaneId(1), event, Some(payload))
            else {
                panic!("not a hook message");
            };
            assert_eq!(
                (event, session, activity, todo, subagent),
                (None, None, None, None, None),
                "{payload}"
            );
        }
    }

    #[test]
    fn a_codex_subagents_approval_request_marks_the_parent_waiting() {
        let payload = include_str!("../tests/fixtures/codex/child_permission_request.json");
        let ClientMsg::Hook {
            event,
            session,
            activity,
            ..
        } = message(PaneId(1), "PermissionRequest", Some(payload))
        else {
            panic!("not a hook message");
        };
        assert_eq!(event, Some(HookEvent::Waiting));
        assert_eq!(session, None);
        assert_eq!(activity.map(|a| a.kind), Some(ActivityKind::Permission));
    }

    #[test]
    fn transcript_path_is_forwarded_except_from_a_codex_subagent() {
        let payload = r#"{"session_id":"abc","transcript_path":"/t/abc.jsonl"}"#;
        let ClientMsg::Hook {
            transcript: path, ..
        } = message(PaneId(1), "Stop", Some(payload))
        else {
            panic!("not a hook message");
        };
        assert_eq!(path.as_deref(), Some("/t/abc.jsonl"));
        for payload in [
            "",
            "{}",
            r#"{"transcript_path":""}"#,
            r#"{"transcript_path":null}"#,
            r#"{"turn_id":"1","agent_id":"a1","transcript_path":"/t/child.jsonl"}"#,
        ] {
            assert_eq!(transcript(payload), None, "{payload}");
        }
    }

    #[test]
    fn finds_a_saved_codex_thread() {
        let tmp = tempfile::tempdir().unwrap();
        let day = tmp.path().join("2026/12/14");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("rollout-2026-12-14T10-00-00-abc.jsonl"), "").unwrap();
        assert!(has_rollout(tmp.path(), "abc"));
        assert!(!has_rollout(tmp.path(), "title-thread"));
        assert!(!has_rollout(&tmp.path().join("missing"), "abc"));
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
    fn pre_tool_use_reports_the_edited_file() {
        for (tool, key) in [
            ("Edit", "file_path"),
            ("Write", "file_path"),
            ("MultiEdit", "file_path"),
            ("NotebookEdit", "notebook_path"),
        ] {
            let payload = format!(r#"{{"tool_name":"{tool}","tool_input":{{"{key}":"a.rs"}}}}"#);
            let ClientMsg::Hook { file, .. } = message(PaneId(1), "PreToolUse", Some(&payload))
            else {
                panic!("not a hook message");
            };
            assert_eq!(file.as_deref(), Some("a.rs"), "{tool}");
        }
    }

    #[test]
    fn read_is_not_a_touch() {
        for payload in [
            r#"{"tool_name":"Read","tool_input":{"file_path":"a.rs"}}"#,
            r#"{"tool_name":"Edit","tool_input":{"file_path":""}}"#,
            "not json",
        ] {
            assert_eq!(touched_file("PreToolUse", Some(payload)), None, "{payload}");
        }
    }

    #[test]
    fn post_tool_use_reports_no_file() {
        let edit = r#"{"tool_name":"Edit","tool_input":{"file_path":"a.rs"}}"#;
        assert_eq!(touched_file("PostToolUse", Some(edit)), None);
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
        let dialog = r#"{"notification_type":"elicitation_dialog","message":"Which account?"}"#;
        assert_eq!(
            activity("Notification", Some(dialog)).map(|a| a.kind),
            Some(ActivityKind::Question)
        );
        for (payload, want) in [
            (Some(idle), HookEvent::Reminder),
            (Some(perm), HookEvent::Waiting),
            (Some(dialog), HookEvent::Waiting),
            (None, HookEvent::Waiting),
        ] {
            assert_eq!(hook_event("Notification", payload), Some(want));
        }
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

    #[test]
    fn follows_a_foreground_subagent() {
        let call = r#"{"tool_name":"Agent","tool_use_id":"t1",
            "tool_input":{"description":"find hooks","subagent_type":"Explore"},
            "tool_response":{"status":"completed"}}"#;
        assert_eq!(
            subagent_op("PreToolUse", Some(call)),
            Some(SubagentOp::Start {
                id: "t1".into(),
                kind: "Explore".into(),
                text: "find hooks".into(),
            })
        );
        assert_eq!(
            subagent_op("PostToolUse", Some(call)),
            Some(SubagentOp::Stop { id: "t1".into() })
        );
        assert_eq!(
            activity("PreToolUse", Some(call)).map(|a| a.text),
            Some("Agent: find hooks".to_owned())
        );
    }

    #[test]
    fn follows_a_background_subagent() {
        let launched = r#"{"tool_name":"Agent","tool_use_id":"t1","tool_input":{},
            "tool_response":{"isAsync":true,"status":"async_launched","agentId":"a1"}}"#;
        assert_eq!(
            subagent_op("PostToolUse", Some(launched)),
            Some(SubagentOp::Rename {
                id: "t1".into(),
                to: "a1".into(),
            })
        );
        assert_eq!(
            subagent_op("SubagentStop", Some(r#"{"agent_id":"a1"}"#)),
            Some(SubagentOp::Stop { id: "a1".into() })
        );
        let stop = r#"{"background_tasks":[
            {"id":"a1","type":"subagent","status":"running"},
            {"id":"a2","type":"subagent","status":"completed"},
            {"id":"b1","type":"shell","status":"running"}]}"#;
        assert_eq!(
            subagent_op("Stop", Some(stop)),
            Some(SubagentOp::Retain {
                ids: vec!["a1".into()]
            })
        );
        assert_eq!(
            subagent_op("Stop", Some("{}")),
            Some(SubagentOp::Retain { ids: Vec::new() })
        );
    }

    #[test]
    fn follows_a_codex_subagent() {
        for (start, stop) in [
            (
                include_str!("../tests/fixtures/codex/subagent_start_v1.json"),
                include_str!("../tests/fixtures/codex/subagent_stop_v1.json"),
            ),
            (
                include_str!("../tests/fixtures/codex/subagent_start_v2.json"),
                include_str!("../tests/fixtures/codex/subagent_stop_v2.json"),
            ),
        ] {
            let Some(SubagentOp::Start { id, kind, text }) =
                subagent_op("SubagentStart", Some(start))
            else {
                panic!("no start from {start}");
            };
            assert!(!id.is_empty() && !kind.is_empty() && text.is_empty());
            assert!(matches!(
                subagent_op("SubagentStop", Some(stop)),
                Some(SubagentOp::Stop { .. })
            ));
        }
    }

    #[test]
    fn a_closed_codex_subagent_stops() {
        let closed = include_str!("../tests/fixtures/codex/post_close_agent_v1_running.json");
        assert_eq!(
            subagent_op("PostToolUse", Some(closed)),
            Some(SubagentOp::Stop {
                id: "01a2756d-e917-7b41-b3e2-82a06ba12c69".into()
            })
        );
    }

    #[test]
    fn a_codex_stop_keeps_the_subagents_left_running() {
        let stop = include_str!("../tests/fixtures/codex/stop.json");
        assert_eq!(subagent_op("Stop", Some(stop)), None);
    }

    #[test]
    fn ignores_calls_that_are_not_the_agents_own_subagents() {
        for payload in [
            r#"{"tool_name":"Agent","tool_use_id":"t1","agent_id":"a1","tool_input":{}}"#,
            r#"{"tool_name":"Agent","tool_input":{}}"#,
            r#"{"tool_name":"Bash","tool_use_id":"t1","tool_input":{}}"#,
        ] {
            assert_eq!(subagent_op("PreToolUse", Some(payload)), None, "{payload}");
        }
        assert_eq!(subagent_op("UserPromptSubmit", Some("{}")), None);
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
    fn todo_op_reads_a_codex_plan() {
        let op = |payload| todo_op("PostToolUse", Some(payload));
        assert_eq!(
            op(include_str!(
                "../tests/fixtures/codex/post_update_plan.json"
            )),
            Some(TodoOp::Replace(vec![
                item("0", "Read code", TodoStatus::Completed),
                item("1", "Write fix", TodoStatus::InProgress),
                item("2", "Run tests", TodoStatus::Pending),
            ]))
        );
        assert_eq!(
            op(include_str!(
                "../tests/fixtures/codex/child_post_update_plan.json"
            )),
            None
        );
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
