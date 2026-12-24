use super::*;
use crate::engine::reports::MAX_SUBAGENTS;
use crate::engine::reports::MAX_TODOS;
use octo_protocol::{AgentState, HookEvent, TodoItem, TodoOp, TodoProgress, TodoStatus};

#[test]
fn hooks_drive_state() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    assert_eq!(engine.panes()[0].state, AgentState::Waiting);
    engine.shutdown();
}

#[test]
fn spawned_at_is_set_at_spawn_and_survives_state_changes() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let info = engine.panes()[0].clone();
    assert!(info.spawned_at > 0);
    assert_eq!(info.spawned_at, info.state_since);
    std::thread::sleep(std::time::Duration::from_millis(5));
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    let after = &engine.panes()[0];
    assert!(after.state_since > info.state_since);
    assert_eq!(after.spawned_at, info.spawned_at);
    engine.shutdown();
}

#[test]
fn hook_state_change_moves_state_since_forward() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let started = engine.panes()[0].state_since;
    assert!(started > 0);
    std::thread::sleep(std::time::Duration::from_millis(5));
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    let info = &engine.panes()[0];
    assert_eq!(info.state, AgentState::Waiting);
    assert!(info.state_since > started);
    engine.shutdown();
}

#[test]
fn hook_activity_is_published_and_replaced() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    engine.hook(id, HookEvent::Working, None, None).unwrap();
    let mut rx = engine.subscribe();

    let tool = act(ActivityKind::Tool, "Edit src/pane.rs");
    engine
        .hook(id, HookEvent::Working, None, tool.clone())
        .unwrap();
    assert!(matches!(rx.try_recv(), Ok(EngineEvent::PaneUpdated(i)) if i.activity == tool));
    engine.hook(id, HookEvent::Working, None, None).unwrap();
    assert!(matches!(rx.try_recv(), Ok(EngineEvent::PaneUpdated(i)) if i.activity.is_none()));
    // The engine cuts long text again.
    let long = "x".repeat(200);
    engine
        .hook(id, HookEvent::Working, None, act(ActivityKind::Tool, &long))
        .unwrap();
    let text = engine.panes()[0].activity.clone().unwrap().text;
    assert_eq!(text.chars().count(), MAX_ACTIVITY_CHARS);
    engine.shutdown();
}

#[test]
fn state_change_clears_activity() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let perm = act(ActivityKind::Permission, "needs permission");
    engine
        .hook(id, HookEvent::Waiting, None, perm.clone())
        .unwrap();
    assert_eq!(engine.panes()[0].activity, perm);
    engine.hook(id, HookEvent::Idle, None, None).unwrap();
    assert_eq!(engine.panes()[0].activity, None);
    engine.shutdown();
}

#[test]
fn hook_session_is_kept_and_announced_once() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let session = || lock(&engine.pane(id).unwrap().state).agent_session.clone();
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    let mut rx = engine.subscribe();
    let report = |session: Option<&str>| {
        let session = session.map(str::to_owned);
        engine.hook(id, HookEvent::Waiting, session, None).unwrap();
    };

    report(Some("abc"));
    report(Some("abc"));
    // A report without an id doesn't forget the one we have.
    report(None);

    assert!(matches!(rx.try_recv(), Ok(EngineEvent::PaneUpdated(_))));
    assert!(rx.try_recv().is_err());
    assert_eq!(session().as_deref(), Some("abc"));
    engine.shutdown();
}

fn item(id: &str, text: &str, status: TodoStatus) -> TodoItem {
    TodoItem {
        id: id.into(),
        text: text.into(),
        status,
    }
}

fn summary(done: u16, total: u16, current: Option<&str>) -> Option<TodoProgress> {
    Some(TodoProgress {
        done,
        total,
        current: current.map(str::to_owned),
    })
}

#[test]
fn todo_ops_publish_only_changes() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    engine.hook(id, HookEvent::Working, None, None).unwrap();
    let mut rx = engine.subscribe();
    let mut apply = |op| {
        engine.todo(id, op).unwrap();
        let mut published = None;
        while let Ok(event) = rx.try_recv() {
            if let EngineEvent::PaneUpdated(info) = event {
                published = Some(info.todos);
            }
        }
        published
    };
    let update = |id: &str, status| TodoOp::Update {
        id: id.into(),
        status,
        text: None,
    };

    let add = TodoOp::Add(item("1", "Writing tests", TodoStatus::Pending));
    assert_eq!(apply(add), Some(summary(0, 1, None)));
    let started = update("1", Some(TodoStatus::InProgress));
    assert_eq!(
        apply(started.clone()),
        Some(summary(0, 1, Some("Writing tests")))
    );
    assert_eq!(apply(started), None);
    assert_eq!(apply(update("9", Some(TodoStatus::Completed))), None);
    let done = update("1", Some(TodoStatus::Completed));
    assert_eq!(apply(done), Some(summary(1, 1, None)));
    assert_eq!(apply(TodoOp::Remove { id: "1".into() }), Some(None));
    assert!(matches!(
        engine.todo(PaneId(999), TodoOp::Replace(Vec::new())),
        Err(CoreError::NoSuchPane(_))
    ));
    engine.shutdown();
}

#[test]
fn todo_list_and_text_are_capped() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let long = "x".repeat(200);
    let items = (0..150)
        .map(|n| item(&n.to_string(), &long, TodoStatus::InProgress))
        .collect();
    engine.todo(id, TodoOp::Replace(items)).unwrap();
    let extra = TodoOp::Add(item("extra", "one more", TodoStatus::Pending));
    engine.todo(id, extra).unwrap();
    let todos = engine.panes()[0].todos.clone().unwrap();
    assert_eq!(usize::from(todos.total), MAX_TODOS);
    assert_eq!(todos.current.unwrap().chars().count(), MAX_ACTIVITY_CHARS);
    engine.shutdown();
}

#[test]
fn todo_list_is_cleared_by_a_new_conversation_only() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let report = |event, session: &str| {
        engine.hook(id, event, Some(session.into()), None).unwrap();
    };
    report(HookEvent::Working, "abc");
    let add = TodoOp::Add(item("1", "Writing tests", TodoStatus::Pending));
    engine.todo(id, add).unwrap();

    // Same conversation, another state.
    report(HookEvent::Idle, "abc");
    assert_eq!(engine.panes()[0].todos, summary(0, 1, None));
    report(HookEvent::Idle, "def");
    assert_eq!(engine.panes()[0].todos, None);
    // The items are gone too, not only the summary.
    let other = TodoOp::Add(item("2", "Other", TodoStatus::Pending));
    engine.todo(id, other).unwrap();
    assert_eq!(engine.panes()[0].todos, summary(0, 1, None));
    engine.shutdown();
}

#[test]
fn todo_list_is_cleared_when_the_pane_exits() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine.spawn(sh("read line")).unwrap();
    let add = TodoOp::Add(item("1", "Writing tests", TodoStatus::Pending));
    engine.todo(id, add).unwrap();
    engine.write(id, b"\n".to_vec()).unwrap();
    wait_for(
        &mut rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
    );
    assert_eq!(engine.panes()[0].todos, None);
    engine.shutdown();
}

#[test]
fn transcript_publishes_once_per_change() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    engine.hook(id, HookEvent::Working, None, None).unwrap();
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut rx = engine.subscribe();
    let mut poll = |text: &str| {
        std::fs::write(file.path(), text).unwrap();
        engine.transcript(id, file.path()).unwrap();
        let mut published = Vec::new();
        while let Ok(event) = rx.try_recv() {
            if let EngineEvent::PaneUpdated(info) = event
                && let Some(usage) = info.usage
            {
                published.push(usage.output);
            }
        }
        published
    };
    let reply = |id: &str| {
        format!(
            r#"{{"type":"assistant","message":{{"id":"{id}","usage":{{"input_tokens":100,"output_tokens":10}}}}}}"#
        ) + "\n"
    };

    assert_eq!(poll(&reply("a")), [10]);
    assert!(poll(&reply("a")).is_empty());
    assert_eq!(poll(&(reply("a") + &reply("b"))), [20]);
    engine.shutdown();
}

#[test]
fn transcript_usage_is_cleared_by_a_new_conversation() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let report = |event, session: &str| {
        engine.hook(id, event, Some(session.into()), None).unwrap();
    };
    let file = tempfile::NamedTempFile::new().unwrap();
    let line = r#"{"type":"assistant","message":{"id":"a","usage":{"input_tokens":100,"output_tokens":10}}}"#;
    std::fs::write(file.path(), format!("{line}\n")).unwrap();

    report(HookEvent::Working, "abc");
    engine.transcript(id, file.path()).unwrap();
    report(HookEvent::Idle, "abc");
    assert!(engine.panes()[0].usage.is_some());
    report(HookEvent::Idle, "def");
    assert_eq!(engine.panes()[0].usage, None);
    // The reader is gone too: the same file is read from the start.
    engine.transcript(id, file.path()).unwrap();
    assert!(engine.panes()[0].usage.is_some());
    engine.shutdown();
}

#[test]
fn catch_up_reads_the_transcript_even_after_exit() {
    let tmp = tempfile::tempdir().unwrap();
    let engine = Engine::new(EngineConfig::default());
    let mut req = sh("read line");
    req.cwd = Some(tmp.path().to_string_lossy().into_owned());
    let id = engine.spawn(req).unwrap();
    assert!(matches!(
        engine.catch_up(id),
        Err(CoreError::NoConversation)
    ));

    let transcript = tmp.path().join("t.jsonl");
    let edit = serde_json::json!({"type": "assistant", "message": {"content": [
        {"type": "tool_use", "name": "Edit", "input": {"file_path": tmp.path().join("a.rs")}},
    ]}});
    std::fs::write(&transcript, format!("{edit}\n")).unwrap();
    engine.transcript(id, &transcript).unwrap();
    assert_eq!(engine.catch_up(id).unwrap().files, ["a.rs"]);

    let mut rx = engine.subscribe();
    engine.write(id, b"\n".to_vec()).unwrap();
    wait_for(
        &mut rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
    );
    assert_eq!(engine.catch_up(id).unwrap().files, ["a.rs"]);
    engine.shutdown();
}

#[test]
fn catch_up_forgets_the_transcript_of_an_earlier_conversation() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let report = |session: &str| {
        engine
            .hook(id, HookEvent::Working, Some(session.into()), None)
            .unwrap();
    };
    let file = tempfile::NamedTempFile::new().unwrap();
    report("abc");
    engine.transcript(id, file.path()).unwrap();
    report("abc");
    assert!(engine.catch_up(id).is_ok());
    report("def");
    assert!(matches!(
        engine.catch_up(id),
        Err(CoreError::NoConversation)
    ));
    engine.shutdown();
}

#[test]
fn a_reported_context_window_replaces_the_guess() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let window = || engine.panes()[0].usage.as_ref().and_then(|u| u.window);
    let file = tempfile::NamedTempFile::new().unwrap();
    let line = r#"{"type":"assistant","message":{"id":"a","model":"claude-opus-5-5","usage":{"input_tokens":100,"output_tokens":10}}}"#;
    std::fs::write(file.path(), format!("{line}\n")).unwrap();

    engine
        .hook(id, HookEvent::Working, Some("abc".into()), None)
        .unwrap();
    engine.transcript(id, file.path()).unwrap();
    assert_eq!(window(), Some(1_000_000));
    engine.context_window(id, Some(400_000), None).unwrap();
    assert_eq!(window(), Some(400_000));
    // A size of 0 says nothing.
    engine.context_window(id, Some(0), None).unwrap();
    assert_eq!(window(), Some(400_000));
    // The percentage is published with it.
    engine.context_window(id, None, Some(15)).unwrap();
    let usage = engine.panes()[0].usage.clone().unwrap();
    assert_eq!(
        (usage.window, usage.used_percent),
        (Some(400_000), Some(15))
    );

    // A new conversation in the same agent keeps the window.
    engine
        .hook(id, HookEvent::Idle, Some("def".into()), None)
        .unwrap();
    assert_eq!(engine.panes()[0].usage, None);
    engine.transcript(id, file.path()).unwrap();
    assert_eq!(window(), Some(400_000));
    assert!(
        engine
            .context_window(PaneId(999), Some(400_000), None)
            .is_err()
    );
    engine.shutdown();
}

#[test]
fn transcript_usage_is_cleared_when_the_pane_exits() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine.spawn(sh("read line")).unwrap();
    let file = tempfile::NamedTempFile::new().unwrap();
    let line = r#"{"type":"assistant","message":{"id":"a","usage":{"input_tokens":100,"output_tokens":10}}}"#;
    std::fs::write(file.path(), format!("{line}\n")).unwrap();
    engine.transcript(id, file.path()).unwrap();
    assert!(engine.panes()[0].usage.is_some());
    engine.write(id, b"\n".to_vec()).unwrap();
    wait_for(
        &mut rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
    );
    assert_eq!(engine.panes()[0].usage, None);
    engine.transcript(id, file.path()).unwrap();
    assert_eq!(engine.panes()[0].usage, None);
    // The reader has forgotten what it read.
    let pane = engine.pane(id).unwrap();
    let reader = format!("{:?}", lock(&pane.usage));
    assert_eq!(reader, format!("{:?}", UsageReader::default()));
    engine.shutdown();
}

#[test]
fn a_slow_transcript_holds_up_only_its_own_pane() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let slow = engine.spawn(sh("exit 0")).unwrap();
    let other = engine.spawn(sh("sleep 5")).unwrap();
    wait_for(
        &mut rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
    );
    let file = tempfile::NamedTempFile::new().unwrap();
    let line = r#"{"type":"assistant","message":{"id":"a","usage":{"input_tokens":100,"output_tokens":10}}}"#;
    std::fs::write(file.path(), format!("{line}\n")).unwrap();

    // As if its transcript were being read.
    let pane = engine.pane(slow).unwrap();
    let reading = lock(&pane.usage);
    let (tx, done) = std::sync::mpsc::channel();
    let worker = engine.clone();
    std::thread::spawn(move || {
        worker.transcript(other, file.path()).unwrap();
        worker.tick(Instant::now());
        worker.close(slow).unwrap();
        tx.send(()).unwrap();
    });
    done.recv_timeout(Duration::from_secs(5))
        .expect("waited for the other pane's transcript");
    drop(reading);
    assert!(engine.panes()[0].usage.is_some());
    engine.shutdown();
}

fn subagent_ids(engine: &Engine) -> Vec<String> {
    let subs = engine.panes().remove(0).subagents;
    subs.into_iter().map(|s| s.id).collect()
}

#[test]
fn subagent_ops_publish_only_changes() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    engine.hook(id, HookEvent::Working, None, None).unwrap();
    let mut rx = engine.subscribe();
    let mut apply = |op| {
        engine.subagent(id, op).unwrap();
        let mut published = false;
        while let Ok(event) = rx.try_recv() {
            published |= matches!(event, EngineEvent::PaneUpdated(_));
        }
        published
    };
    let rename = SubagentOp::Rename {
        id: "t1".into(),
        to: "a1".into(),
    };
    let stop = SubagentOp::Stop { id: "a1".into() };
    let retain = SubagentOp::Retain {
        ids: vec!["t2".into(), "unknown".into()],
    };

    assert!(apply(start("t1")));
    assert!(!apply(start("t1")));
    assert!(apply(start("t2")));
    assert!(apply(rename.clone()));
    assert!(!apply(rename));
    assert_eq!(subagent_ids(&engine), ["a1", "t2"]);
    assert!(apply(stop.clone()));
    assert!(!apply(stop));
    assert!(apply(start("t3")));
    assert!(apply(retain.clone()));
    assert!(!apply(retain));
    assert_eq!(subagent_ids(&engine), ["t2"]);
    engine.shutdown();
}

#[test]
fn subagent_list_is_capped() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    for n in 0..=MAX_SUBAGENTS {
        engine.subagent(id, start(&n.to_string())).unwrap();
    }
    assert_eq!(subagent_ids(&engine).len(), MAX_SUBAGENTS);
    engine.shutdown();
}

#[test]
fn subagent_list_is_cleared_by_a_new_conversation_only() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let hook = |session: &str| {
        let session = Some(session.into());
        engine.hook(id, HookEvent::Working, session, None).unwrap();
    };
    hook("one");
    engine.subagent(id, start("t1")).unwrap();
    hook("one");
    assert_eq!(subagent_ids(&engine), ["t1"]);
    hook("two");
    assert!(subagent_ids(&engine).is_empty());
    engine.shutdown();
}

#[test]
fn subagent_list_is_cleared_when_the_pane_exits() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine.spawn(sh("read line")).unwrap();
    engine.subagent(id, start("t1")).unwrap();
    engine.write(id, b"\n".to_vec()).unwrap();
    wait_for(
        &mut rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
    );
    assert!(subagent_ids(&engine).is_empty());
    engine.shutdown();
}

#[test]
fn touch_is_published_relative_to_the_worktree() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let cwd = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
    let mut rx = engine.subscribe();

    engine.touch(id, &cwd.join("src/new.rs").to_string_lossy())?;

    assert!(matches!(
        rx.try_recv(),
        Ok(EngineEvent::PaneUpdated(info))
            if info.touched.len() == 1 && info.touched[0].path == "src/new.rs"
    ));
    assert!(matches!(
        engine.touch(PaneId(999), "a"),
        Err(CoreError::NoSuchPane(_))
    ));
    engine.shutdown();
    Ok(())
}
