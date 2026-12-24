//! End-to-end: a real daemon on a temp socket, real clients, real PTYs.

#![allow(clippy::unwrap_used)] // test helpers outside #[test] fns

use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use octo_client::{ClientError, Connection, connect};
use octo_core::profile;
use octo_protocol::{
    Activity, ActivityKind, AgentState, ClientKind, ClientMsg, GithubStatus, HookEvent,
    PROTOCOL_VERSION, PaneId, ServerMsg, Size, SpawnRequest, SubagentOp, TodoItem, TodoOp,
    TodoProgress, TodoStatus, WaitFor, WorkspaceId,
};
use octo_server::{Notifier, ServerConfig, WebBind, WebConfig, run};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

async fn start_server() -> (tempfile::TempDir, PathBuf) {
    start_server_with(Notifier::Off).await
}

async fn start_server_with(notifier: Notifier) -> (tempfile::TempDir, PathBuf) {
    start(notifier, None).await
}

/// With `web`, the daemon can serve the phone view on a free local port; the
/// value says whether the page may type into agents.
async fn start(notifier: Notifier, web: Option<bool>) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("test.sock");
    let config = ServerConfig {
        socket_path: socket.clone(),
        agent_hooks: None,
        notifier,
        state_path: None,
        profiles: profile::builtin(),
        overlap_ignore: octo_core::default_ignore(),
        update_cache: None,
        web: web.map(|reply| WebConfig {
            enabled: false,
            bind: WebBind::Ip(std::net::Ipv4Addr::LOCALHOST.into()),
            port: 0,
            reply,
            allow_lan_reply: false,
            spawn: false,
            quick_replies: Vec::new(),
            devices_path: dir.path().join("web-devices"),
        }),
        push: None,
        awake: None,
    };
    tokio::spawn(run(config));
    wait_for(&socket).await;
    (dir, socket)
}

async fn wait_for(socket: &Path) {
    for _ in 0..200 {
        if socket.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn sh(script: &str) -> ClientMsg {
    ClientMsg::Spawn(SpawnRequest {
        command: vec!["sh".into(), "-c".into(), script.into()],
        cwd: Some("/".into()),
        ..SpawnRequest::profile("test")
    })
}

/// Reads messages until `pred` matches, with a timeout.
async fn recv_until(
    conn: &mut Connection,
    mut pred: impl FnMut(&ServerMsg) -> bool,
) -> Vec<ServerMsg> {
    let mut seen = Vec::new();
    let res = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let msg = conn.recv().await.unwrap();
            let done = pred(&msg);
            seen.push(msg);
            if done {
                return;
            }
        }
    })
    .await;
    assert!(res.is_ok(), "timed out; saw {seen:?}");
    seen
}

async fn control(socket: &Path) -> Connection {
    connect(socket, ClientKind::Control).await.unwrap().0
}

#[tokio::test(flavor = "multi_thread")]
async fn attach_receives_spawned_pane_output() {
    let (_dir, socket) = start_server().await;
    let (mut attach, welcome) = connect(&socket, ClientKind::Attach).await.unwrap();
    assert!(welcome.panes.is_empty());
    assert!(welcome.profiles.contains(&"claude".to_owned()));

    attach
        .send(&sh("echo hi-from-octo; sleep 5"))
        .await
        .unwrap();
    let mut text = String::new();
    // The reply can arrive after the pane's first output.
    let mut spawned = false;
    let msgs = recv_until(&mut attach, |m| {
        spawned |= matches!(m, ServerMsg::Spawned { .. });
        // Early output may already be part of the first snapshot.
        if let ServerMsg::Output { data, .. } | ServerMsg::Snapshot { data, .. } = m {
            text.push_str(&String::from_utf8_lossy(data));
        }
        spawned && text.contains("hi-from-octo")
    })
    .await;
    assert!(msgs.iter().any(|m| matches!(m, ServerMsg::PaneAdded(_))));
    assert!(msgs.iter().any(|m| matches!(m, ServerMsg::Snapshot { .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_is_typed_into_a_custom_command_and_input_follows() {
    let (_dir, socket) = start_server().await;
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();
    attach
        .send(&ClientMsg::Spawn(SpawnRequest {
            command: vec!["sh".into()],
            cwd: Some("/".into()),
            prompt: Some("echo first-$((1+1))".into()),
            ..SpawnRequest::profile("test")
        }))
        .await
        .unwrap();
    let mut ctl = control(&socket).await;
    let pane = loop {
        let (_, welcome) = connect(&socket, ClientKind::Control).await.unwrap();
        if let Some(p) = welcome.panes.first() {
            break p.id;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    ctl.request(&ClientMsg::Input {
        pane,
        data: b"echo second-$((2+2))\r".to_vec(),
    })
    .await
    .unwrap();
    let mut text = String::new();
    recv_until(&mut attach, |m| {
        if let ServerMsg::Output { data, .. } | ServerMsg::Snapshot { data, .. } = m {
            text.push_str(&String::from_utf8_lossy(data));
        }
        text.contains("first-2") && text.contains("second-4")
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn late_attach_gets_snapshot_of_existing_pane() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Spawned { pane } = ctl
        .request(&sh("echo early-output; sleep 5"))
        .await
        .unwrap()
    else {
        panic!("expected Spawned")
    };
    tokio::time::sleep(Duration::from_millis(300)).await;

    let (mut attach, welcome) = connect(&socket, ClientKind::Attach).await.unwrap();
    assert_eq!(welcome.panes.len(), 1);
    let msgs = recv_until(&mut attach, |m| matches!(m, ServerMsg::Snapshot { .. })).await;
    let Some(ServerMsg::Snapshot { pane: p, data, .. }) = msgs.last() else {
        unreachable!()
    };
    assert_eq!(*p, pane);
    assert!(String::from_utf8_lossy(data).contains("early-output"));
}

#[tokio::test(flavor = "multi_thread")]
async fn late_attach_gets_scrollback() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let size = Size { rows: 5, cols: 20 };
    assert_eq!(
        ctl.request(&ClientMsg::Resize {
            default: size,
            panes: Vec::new()
        })
        .await
        .unwrap(),
        ServerMsg::Ok
    );
    let ServerMsg::Spawned { .. } = ctl.request(&sh("seq 1 100; sleep 5")).await.unwrap() else {
        panic!("expected Spawned")
    };
    tokio::time::sleep(Duration::from_millis(300)).await;

    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();
    let msgs = recv_until(&mut attach, |m| matches!(m, ServerMsg::Snapshot { .. })).await;
    let Some(ServerMsg::Snapshot { data, .. }) = msgs.last() else {
        unreachable!()
    };
    let rows = NonZeroU16::new(size.rows).unwrap();
    let cols = NonZeroU16::new(size.cols).unwrap();
    let mut parser = vt100::Parser::new(rows, cols, 2000);
    parser.process(data);
    let screen = parser.screen_mut();
    screen.set_scrollback(screen.scrollback_len());
    assert_eq!(screen.rows(0, size.cols).next().as_deref(), Some("1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn hooks_and_close_update_attached_clients() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Spawned { pane } = ctl.request(&sh("sleep 5")).await.unwrap() else {
        panic!("expected Spawned")
    };
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();

    let hook = ClientMsg::Hook {
        pane,
        event: Some(HookEvent::Waiting),
        session: None,
        activity: None,
        todo: None,
        subagent: None,
        transcript: None,
        file: None,
    };
    assert_eq!(ctl.request(&hook).await.unwrap(), ServerMsg::Ok);
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.state == AgentState::Waiting),
    )
    .await;

    assert_eq!(
        ctl.request(&ClientMsg::Close { pane }).await.unwrap(),
        ServerMsg::Ok
    );
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneRemoved { pane: p } if *p == pane),
    )
    .await;

    let missing = ClientMsg::Close { pane: PaneId(999) };
    assert!(matches!(
        ctl.request(&missing).await.unwrap(),
        ServerMsg::Error { .. }
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn hook_todo_updates_attached_clients() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Spawned { pane } = ctl.request(&sh("sleep 5")).await.unwrap() else {
        panic!("expected Spawned")
    };
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();

    // A new session id and a todo in one report: the todo must survive.
    let hook = |pane| ClientMsg::Hook {
        pane,
        event: Some(HookEvent::Working),
        session: Some("abc".into()),
        activity: None,
        todo: Some(TodoOp::Add(TodoItem {
            id: "1".into(),
            text: "Writing tests".into(),
            status: TodoStatus::InProgress,
        })),
        subagent: None,
        transcript: None,
        file: None,
    };
    assert_eq!(ctl.request(&hook(pane)).await.unwrap(), ServerMsg::Ok);
    let expected = Some(TodoProgress {
        done: 0,
        total: 1,
        current: Some("Writing tests".into()),
    });
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.todos == expected),
    )
    .await;

    assert!(matches!(
        ctl.request(&hook(PaneId(999))).await.unwrap(),
        ServerMsg::Error { .. }
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn hook_file_updates_attached_clients() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Spawned { pane } = ctl.request(&sh("sleep 5")).await.unwrap() else {
        panic!("expected Spawned")
    };
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();

    // The pane runs in `/`, so the path is published without it. No event:
    // the file alone must be applied.
    let hook = |pane| ClientMsg::Hook {
        pane,
        event: None,
        session: None,
        activity: None,
        todo: None,
        subagent: None,
        transcript: None,
        file: Some("/src/lib.rs".into()),
    };
    assert_eq!(ctl.request(&hook(pane)).await.unwrap(), ServerMsg::Ok);
    recv_until(&mut attach, |m| {
        matches!(m, ServerMsg::PaneUpdated(i)
            if i.touched.first().is_some_and(|t| t.path == "src/lib.rs"))
    })
    .await;

    assert!(matches!(
        ctl.request(&hook(PaneId(999))).await.unwrap(),
        ServerMsg::Error { .. }
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn hook_usage_updates_attached_clients() {
    let (dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Spawned { pane } = ctl.request(&sh("sleep 5")).await.unwrap() else {
        panic!("expected Spawned")
    };
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();

    let hook = |path: &Path| ClientMsg::Hook {
        pane,
        event: Some(HookEvent::Working),
        session: Some("abc".into()),
        activity: None,
        todo: None,
        subagent: None,
        transcript: Some(path.to_str().unwrap().to_owned()),
        file: None,
    };
    // A transcript that can't be read doesn't fail the hook.
    let missing = dir.path().join("missing.jsonl");
    assert_eq!(ctl.request(&hook(&missing)).await.unwrap(), ServerMsg::Ok);

    let path = dir.path().join("abc.jsonl");
    std::fs::write(
        &path,
        concat!(
            r#"{"type":"assistant","message":{"id":"m1","usage":{"input_tokens":100,"#,
            r#""cache_read_input_tokens":1000,"cache_creation_input_tokens":20,"output_tokens":30}}}"#,
            "\n"
        ),
    )
    .unwrap();
    assert_eq!(ctl.request(&hook(&path)).await.unwrap(), ServerMsg::Ok);
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.usage.as_ref().is_some_and(|u| u.context == 1150)),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn catch_up_reads_the_transcript_a_hook_named() {
    let (dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Spawned { pane } = ctl.request(&sh("sleep 5")).await.unwrap() else {
        panic!("expected Spawned")
    };
    let ask = ClientMsg::CatchUp { pane };
    assert!(matches!(
        ctl.request(&ask).await.unwrap(),
        ServerMsg::Error { .. }
    ));

    let path = dir.path().join("abc.jsonl");
    std::fs::write(
        &path,
        concat!(
            r#"{"type":"user","message":{"role":"user","content":"fix the bug"}}"#,
            "\n"
        ),
    )
    .unwrap();
    let hook = ClientMsg::Hook {
        pane,
        event: Some(HookEvent::Working),
        session: Some("abc".into()),
        activity: None,
        todo: None,
        subagent: None,
        transcript: Some(path.to_str().unwrap().to_owned()),
        file: None,
    };
    assert_eq!(ctl.request(&hook).await.unwrap(), ServerMsg::Ok);
    let reply = ctl.request(&ask).await.unwrap();
    assert!(
        matches!(&reply, ServerMsg::CatchUp { pane: p, catch_up }
            if *p == pane && catch_up.prompt.as_deref() == Some("fix the bug")),
        "{reply:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn hook_subagent_updates_attached_clients() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Spawned { pane } = ctl.request(&sh("sleep 5")).await.unwrap() else {
        panic!("expected Spawned")
    };
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();

    let hook = |pane, op| ClientMsg::Hook {
        pane,
        event: None,
        session: None,
        activity: None,
        todo: None,
        subagent: Some(op),
        transcript: None,
        file: None,
    };
    let start = SubagentOp::Start {
        id: "t1".into(),
        kind: "Explore".into(),
        text: "find hooks".into(),
    };
    assert_eq!(
        ctl.request(&hook(pane, start.clone())).await.unwrap(),
        ServerMsg::Ok
    );
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.subagents.len() == 1),
    )
    .await;

    assert!(matches!(
        ctl.request(&hook(PaneId(999), start)).await.unwrap(),
        ServerMsg::Error { .. }
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_prompt_is_delivered_when_the_turn_ends() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    // Takes bracketed paste and prints what it receives.
    let pane = spawn_pane(&mut ctl, "stty -echo; printf '\\033[?2004hready'; cat -v").await;
    capture_until(&mut ctl, pane, "ready").await;
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();
    hook(&mut ctl, pane, HookEvent::Working).await;

    let queue = |pane, text: &str| ClientMsg::Queue {
        pane,
        text: text.into(),
    };
    for (msg, expected) in [
        (queue(pane, "dropped"), 1),
        (ClientMsg::ClearQueue { pane }, 0),
        (queue(pane, "hello"), 1),
    ] {
        assert_eq!(ctl.request(&msg).await.unwrap(), ServerMsg::Ok);
        recv_until(
            &mut attach,
            |m| matches!(m, ServerMsg::PaneUpdated(i) if i.queued.len() == expected),
        )
        .await;
    }

    hook(&mut ctl, pane, HookEvent::Waiting).await;
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.queued.is_empty()),
    )
    .await;
    // The line is only read once Enter follows the paste.
    let text = capture_until(&mut ctl, pane, "hello^[[201~").await;
    assert!(!text.contains("dropped"), "got {text:?}");

    for msg in [
        queue(PaneId(999), "x"),
        ClientMsg::ClearQueue { pane: PaneId(999) },
    ] {
        assert!(matches!(
            ctl.request(&msg).await.unwrap(),
            ServerMsg::Error { .. }
        ));
    }
}

/// Captures the pane until its screen contains `needle`, and returns it.
async fn capture_until(ctl: &mut Connection, pane: PaneId, needle: &str) -> String {
    let msg = ClientMsg::Capture {
        pane,
        scrollback: false,
    };
    let mut text = String::new();
    for _ in 0..100 {
        if let ServerMsg::Captured { text: t, .. } = ctl.request(&msg).await.unwrap() {
            text = t;
        }
        if text.contains(needle) {
            return text;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never saw {needle:?}; got {text:?}");
}

/// A notifier that appends the pane name to the returned file.
fn recording_notifier() -> (tempfile::TempDir, PathBuf, Notifier) {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let script = format!("echo \"$OCTO_NOTIFY_NAME\" >> '{}'", out.display());
    (dir, out, Notifier::Command(script))
}

/// Spawns a quiet pane and reports it as waiting through a hook.
async fn spawn_waiting_pane(ctl: &mut Connection) {
    let ServerMsg::Spawned { pane } = ctl.request(&sh("sleep 5")).await.unwrap() else {
        panic!("expected Spawned")
    };
    let hook = ClientMsg::Hook {
        pane,
        event: Some(HookEvent::Waiting),
        session: None,
        activity: None,
        todo: None,
        subagent: None,
        transcript: None,
        file: None,
    };
    assert_eq!(ctl.request(&hook).await.unwrap(), ServerMsg::Ok);
}

#[tokio::test(flavor = "multi_thread")]
async fn notifies_when_a_pane_waits_while_detached() {
    let (_out_dir, out, notifier) = recording_notifier();
    let (_dir, socket) = start_server_with(notifier).await;
    let mut ctl = control(&socket).await;
    spawn_waiting_pane(&mut ctl).await;

    let written = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let text = std::fs::read_to_string(&out).unwrap_or_default();
            if text.ends_with('\n') {
                return text;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the notifier never ran");
    assert_eq!(written, "test\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn does_not_notify_while_a_client_is_attached() {
    let (_out_dir, out, notifier) = recording_notifier();
    let (_dir, socket) = start_server_with(notifier).await;
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();
    let mut ctl = control(&socket).await;
    spawn_waiting_pane(&mut ctl).await;

    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.state == AgentState::Waiting),
    )
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!out.exists(), "notified despite an attached client");
}

fn git(repo: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=octo", "-c", "user.email=octo@localhost"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn worktree_pane_reports_branch_and_closes_cleanly() {
    let (_dir, socket) = start_server().await;
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q"]);
    git(
        repo.path(),
        &["commit", "-q", "--allow-empty", "-m", "init"],
    );

    let mut ctl = control(&socket).await;
    let spawn = ClientMsg::Spawn(SpawnRequest {
        command: vec!["sh".into(), "-c".into(), "sleep 5".into()],
        cwd: Some(repo.path().to_str().unwrap().to_owned()),
        worktree: true,
        ..SpawnRequest::profile("test")
    });
    let ServerMsg::Spawned { pane } = ctl.request(&spawn).await.unwrap() else {
        panic!("expected Spawned")
    };
    let ServerMsg::Panes(panes) = ctl.request(&ClientMsg::ListPanes).await.unwrap() else {
        panic!("expected Panes")
    };
    let branch = panes[0].branch.as_deref().unwrap();
    assert!(branch.starts_with("octo/"), "branch: {branch}");

    assert_eq!(
        ctl.request(&ClientMsg::Close { pane }).await.unwrap(),
        ServerMsg::Ok
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn worktree_changes_are_reported_reviewed_and_merged() {
    let (_dir, socket) = start_server().await;
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q"]);
    // The daemon commits with the repository's own configuration.
    git(repo.path(), &["config", "user.name", "octo"]);
    git(repo.path(), &["config", "user.email", "octo@localhost"]);
    git(repo.path(), &["config", "commit.gpgsign", "false"]);
    git(
        repo.path(),
        &["commit", "-q", "--allow-empty", "-m", "init"],
    );

    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();
    let spawn = ClientMsg::Spawn(SpawnRequest {
        command: vec![
            "sh".into(),
            "-c".into(),
            "echo work > new.txt; sleep 30".into(),
        ],
        cwd: Some(repo.path().to_str().unwrap().to_owned()),
        worktree: true,
        ..SpawnRequest::profile("test")
    });
    attach.send(&spawn).await.unwrap();
    let msgs = recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.changes.is_some_and(|c| c.files == 1)),
    )
    .await;
    let Some(ServerMsg::PaneUpdated(info)) = msgs.last() else {
        unreachable!()
    };
    let pane = info.id;

    attach.send(&ClientMsg::Diff { pane }).await.unwrap();
    let msgs = recv_until(&mut attach, |m| matches!(m, ServerMsg::Diff { .. })).await;
    let Some(ServerMsg::Diff { text, .. }) = msgs.last() else {
        unreachable!()
    };
    assert!(text.contains("new.txt"), "diff: {text}");

    attach.send(&ClientMsg::Merge { pane }).await.unwrap();
    // The reply and the event can arrive in either order.
    let (mut noticed, mut removed) = (false, false);
    recv_until(&mut attach, |m| {
        noticed |= matches!(m, ServerMsg::Notice { message } if message.starts_with("merged "));
        removed |= matches!(m, ServerMsg::PaneRemoved { pane: p } if *p == pane);
        noticed && removed
    })
    .await;

    assert_eq!(
        std::fs::read_to_string(repo.path().join("new.txt")).unwrap(),
        "work\n"
    );
    let log = std::process::Command::new("git")
        .arg("-C")
        .arg(repo.path())
        .args(["rev-list", "--count", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "2");
}

/// One worker thread, so that a request blocking it would stop everything.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn slow_git_stalls_neither_its_client_nor_the_daemon() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, socket) = start_server().await;
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q"]);
    git(
        repo.path(),
        &["commit", "-q", "--allow-empty", "-m", "init"],
    );
    // Checking out a worktree takes until `go` appears.
    let go = repo.path().join(".git/go");
    let hooks = repo.path().join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    let script = format!(
        "#!/bin/sh\nn=0\n\
         while [ ! -e '{}' ] && [ $n -lt 1000 ]; do sleep 0.01; n=$((n + 1)); done\n",
        go.display()
    );
    std::fs::write(&hook, script).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();

    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();
    let slow = ClientMsg::Spawn(SpawnRequest {
        command: vec!["sh".into(), "-c".into(), "sleep 5".into()],
        cwd: Some(repo.path().to_str().unwrap().to_owned()),
        worktree: true,
        name: Some("slow".into()),
        ..SpawnRequest::profile("test")
    });
    attach.send(&slow).await.unwrap();
    attach.send(&sh("sleep 5")).await.unwrap();
    attach.send(&ClientMsg::ListPanes).await.unwrap();
    // Answered before the spawns, which keep their order.
    let msgs = recv_until(&mut attach, |m| matches!(m, ServerMsg::Panes(_))).await;
    assert_eq!(msgs.last(), Some(&ServerMsg::Panes(Vec::new())));
    let other = tokio::time::timeout(Duration::from_secs(5), control(&socket)).await;
    let mut other = other.expect("the daemon is stalled");

    std::fs::write(&go, "").unwrap();
    let mut spawned = Vec::new();
    recv_until(&mut attach, |m| {
        if let ServerMsg::Spawned { pane } = m {
            spawned.push(*pane);
        }
        spawned.len() == 2
    })
    .await;
    let ServerMsg::Panes(panes) = other.request(&ClientMsg::ListPanes).await.unwrap() else {
        panic!("expected Panes")
    };
    let first = panes.iter().find(|p| p.id == spawned[0]).unwrap();
    assert_eq!(first.name, "slow");
}

#[tokio::test(flavor = "multi_thread")]
async fn worktree_conflict_is_resolved_after_an_update() {
    let (_dir, socket) = start_server().await;
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q"]);
    git(repo.path(), &["config", "user.name", "octo"]);
    git(repo.path(), &["config", "user.email", "octo@localhost"]);
    git(repo.path(), &["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.path().join("a.txt"), "line\n").unwrap();
    git(repo.path(), &["add", "a.txt"]);
    git(repo.path(), &["commit", "-q", "-m", "init"]);

    let mut ctl = control(&socket).await;
    let spawn = ClientMsg::Spawn(SpawnRequest {
        command: vec!["sh".into(), "-c".into(), "sleep 30".into()],
        cwd: Some(repo.path().to_str().unwrap().to_owned()),
        worktree: true,
        ..SpawnRequest::profile("test")
    });
    let mut panes = Vec::new();
    for edit in ["from a\n", "from b\n"] {
        let ServerMsg::Spawned { pane } = ctl.request(&spawn).await.unwrap() else {
            panic!("expected Spawned")
        };
        let ServerMsg::Panes(list) = ctl.request(&ClientMsg::ListPanes).await.unwrap() else {
            panic!("expected Panes")
        };
        let info = list.into_iter().find(|p| p.id == pane).unwrap();
        let path = PathBuf::from(info.cwd.unwrap());
        std::fs::write(path.join("a.txt"), edit).unwrap();
        panes.push((pane, path));
    }
    let (a, (b, path)) = (panes[0].0, panes.remove(1));
    let files = vec!["a.txt".to_owned()];

    let reply = ctl.request(&ClientMsg::Merge { pane: a }).await.unwrap();
    assert!(matches!(reply, ServerMsg::Notice { .. }), "{reply:?}");
    assert_eq!(
        ctl.request(&ClientMsg::Merge { pane: b }).await.unwrap(),
        ServerMsg::MergeConflict {
            pane: b,
            files: files.clone()
        }
    );
    assert_eq!(
        ctl.request(&ClientMsg::Update { pane: b }).await.unwrap(),
        ServerMsg::UpdateConflict { pane: b, files }
    );

    std::fs::write(path.join("a.txt"), "from a\nfrom b\n").unwrap();
    git(&path, &["add", "a.txt"]);
    git(&path, &["commit", "-q", "--no-edit"]);
    let reply = ctl.request(&ClientMsg::Merge { pane: b }).await.unwrap();
    assert!(matches!(reply, ServerMsg::Notice { .. }), "{reply:?}");
    assert_eq!(
        std::fs::read_to_string(repo.path().join("a.txt")).unwrap(),
        "from a\nfrom b\n"
    );
}

/// A push that hangs and then fails, so that `gh` is never run.
#[tokio::test(flavor = "multi_thread")]
async fn open_pr_does_not_block_later_requests() {
    use std::os::unix::fs::PermissionsExt;

    let (_dir, socket) = start_server().await;
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "-q", "--bare"]);
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q"]);
    git(repo.path(), &["config", "user.name", "octo"]);
    git(repo.path(), &["config", "user.email", "octo@localhost"]);
    git(repo.path(), &["config", "commit.gpgsign", "false"]);
    git(
        repo.path(),
        &["commit", "-q", "--allow-empty", "-m", "init"],
    );
    let url = remote.path().to_str().unwrap();
    git(repo.path(), &["remote", "add", "origin", url]);
    // Overrides any global `core.hooksPath`.
    let hooks = repo.path().join(".git/hooks");
    git(
        repo.path(),
        &["config", "core.hooksPath", hooks.to_str().unwrap()],
    );
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("pre-push");
    std::fs::write(&hook, "#!/bin/sh\nsleep 2\necho slow-hook >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();

    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();
    let spawn = ClientMsg::Spawn(SpawnRequest {
        command: vec![
            "sh".into(),
            "-c".into(),
            "echo work > new.txt; sleep 30".into(),
        ],
        cwd: Some(repo.path().to_str().unwrap().to_owned()),
        worktree: true,
        ..SpawnRequest::profile("test")
    });
    attach.send(&spawn).await.unwrap();
    let msgs = recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.changes.is_some_and(|c| c.files == 1)),
    )
    .await;
    let Some(ServerMsg::PaneUpdated(info)) = msgs.last() else {
        unreachable!()
    };

    let open = ClientMsg::OpenPr {
        pane: info.id,
        title: Some("work".into()),
    };
    attach.send(&open).await.unwrap();
    let create = ClientMsg::CreateWorkspace {
        name: None,
        cwd: None,
    };
    attach.send(&create).await.unwrap();

    let failed =
        |m: &ServerMsg| matches!(m, ServerMsg::Error { message } if message.contains("slow-hook"));
    let msgs = recv_until(&mut attach, |m| {
        matches!(m, ServerMsg::WorkspaceCreated { .. })
    })
    .await;
    assert!(!msgs.iter().any(failed), "answered in order: {msgs:?}");
    recv_until(&mut attach, failed).await;

    // A control connection gets the same reply.
    let reply = control(&socket).await.request(&open).await.unwrap();
    assert!(failed(&reply), "{reply:?}");
}

/// Requests that are refused before `gh` would run.
#[tokio::test(flavor = "multi_thread")]
async fn issue_requests_answer_on_both_kinds_of_connection() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();

    let list = ClientMsg::ListIssues {
        cwd: Some("/no/such/folder".into()),
    };
    // A custom command would run the issue's text as commands.
    let ClientMsg::Spawn(req) = sh("sleep 30") else {
        unreachable!()
    };
    let spawn = ClientMsg::Spawn(SpawnRequest {
        issue: Some(1),
        ..req
    });
    for (request, expected) in [(list, "/no/such/folder"), (spawn, "prompt as an argument")] {
        let failed =
            |m: &ServerMsg| matches!(m, ServerMsg::Error { message } if message.contains(expected));
        let reply = ctl.request(&request).await.unwrap();
        assert!(failed(&reply), "{reply:?}");
        attach.send(&request).await.unwrap();
        recv_until(&mut attach, failed).await;
    }
}

/// A repository without a GitHub remote, so that `gh` is never run, and a
/// folder that isn't there.
#[tokio::test(flavor = "multi_thread")]
async fn launch_requests_answer_on_both_kinds_of_connection() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q"]);
    let folder = repo.path().to_string_lossy().into_owned();

    for (cwd, is_repo) in [(folder, true), ("/no/such/folder".to_owned(), false)] {
        let ask = ClientMsg::RepoInfo { cwd: cwd.clone() };
        let answered = |m: &ServerMsg| matches!(m, ServerMsg::RepoInfo { cwd: c, info } if *c == cwd && info.repo == is_repo);
        let reply = ctl.request(&ask).await.unwrap();
        assert!(answered(&reply), "{reply:?}");
        attach.send(&ask).await.unwrap();
        recv_until(&mut attach, answered).await;

        let ask = ClientMsg::GithubInfo { cwd: cwd.clone() };
        let expected = ServerMsg::GithubInfo {
            cwd: cwd.clone(),
            status: GithubStatus::NoRemote,
        };
        assert_eq!(ctl.request(&ask).await.unwrap(), expected);
        attach.send(&ask).await.unwrap();
        recv_until(&mut attach, |m| *m == expected).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn pr_requests_without_a_pull_request_answer_an_error() {
    let (_dir, socket) = start_server().await;
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q"]);
    git(repo.path(), &["config", "user.name", "octo"]);
    git(repo.path(), &["config", "user.email", "octo@localhost"]);
    git(repo.path(), &["config", "commit.gpgsign", "false"]);
    git(
        repo.path(),
        &["commit", "-q", "--allow-empty", "-m", "init"],
    );
    let spawn = ClientMsg::Spawn(SpawnRequest {
        command: vec!["sh".into(), "-c".into(), "sleep 30".into()],
        cwd: Some(repo.path().to_str().unwrap().to_owned()),
        worktree: true,
        ..SpawnRequest::profile("test")
    });
    let mut ctl = control(&socket).await;
    let reply = ctl.request(&spawn).await.unwrap();
    let ServerMsg::Spawned { pane } = reply else {
        panic!("unexpected reply: {reply:?}");
    };

    let refused = |m: &ServerMsg| matches!(m, ServerMsg::Error { message } if message.contains("pull request"));
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();
    for request in [
        ClientMsg::CleanUpPr { pane },
        ClientMsg::PrFeedback { pane },
    ] {
        let reply = ctl.request(&request).await.unwrap();
        assert!(refused(&reply), "{reply:?}");
        attach.send(&request).await.unwrap();
        recv_until(&mut attach, refused).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_protocol_mismatch_and_shuts_down() {
    let (_dir, socket) = start_server().await;

    // Hand-rolled Hello with a wrong version.
    let stream = tokio::net::UnixStream::connect(&socket).await.unwrap();
    let (mut rd, mut wr) = stream.into_split();
    let hello = ClientMsg::Hello {
        protocol_version: PROTOCOL_VERSION + 1,
        kind: ClientKind::Control,
    };
    octo_protocol::write_msg(&mut wr, &hello).await.unwrap();
    let reply: ServerMsg = octo_protocol::read_msg(&mut rd).await.unwrap().unwrap();
    assert!(matches!(reply, ServerMsg::Error { message } if message.contains("mismatch")));

    let mut ctl = control(&socket).await;
    assert_eq!(
        ctl.request(&ClientMsg::Shutdown).await.unwrap(),
        ServerMsg::Ok
    );
    for _ in 0..200 {
        if !socket.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(matches!(
        connect(&socket, ClientKind::Control).await,
        Err(ClientError::NotRunning)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_brings_panes_back_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("test.sock");
    let config = ServerConfig {
        socket_path: socket.clone(),
        agent_hooks: None,
        notifier: Notifier::Off,
        state_path: Some(dir.path().join("state/test.panes.json")),
        profiles: profile::builtin(),
        overlap_ignore: octo_core::default_ignore(),
        update_cache: None,
        web: None,
        push: None,
        awake: None,
    };

    let server = tokio::spawn(run(config.clone()));
    wait_for(&socket).await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Spawned { .. } = ctl.request(&sh("sleep 30")).await.unwrap() else {
        panic!("expected Spawned")
    };
    // At once: the shutdown itself must save what is still pending.
    assert_eq!(
        ctl.request(&ClientMsg::Shutdown).await.unwrap(),
        ServerMsg::Ok
    );
    server.await.unwrap().unwrap();

    tokio::spawn(run(config));
    wait_for(&socket).await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Panes(panes) = ctl.request(&ClientMsg::ListPanes).await.unwrap() else {
        panic!("expected Panes")
    };
    assert_eq!(panes.len(), 1, "panes: {panes:?}");
    assert_eq!(panes[0].name, "test");
    assert!(panes[0].restored);
}

async fn hook(ctl: &mut Connection, pane: PaneId, event: HookEvent) {
    hook_with(ctl, pane, event, None).await;
}

async fn hook_with(
    ctl: &mut Connection,
    pane: PaneId,
    event: HookEvent,
    activity: Option<Activity>,
) {
    let msg = ClientMsg::Hook {
        pane,
        event: Some(event),
        session: None,
        activity,
        todo: None,
        subagent: None,
        transcript: None,
        file: None,
    };
    assert_eq!(ctl.request(&msg).await.unwrap(), ServerMsg::Ok);
}

#[tokio::test(flavor = "multi_thread")]
async fn activity_reaches_attached_clients() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let pane = spawn_pane(&mut ctl, "sleep 5").await;
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();

    let perm = Activity {
        kind: ActivityKind::Permission,
        text: "Claude needs your permission to use Bash".into(),
    };
    hook_with(&mut ctl, pane, HookEvent::Waiting, Some(perm.clone())).await;
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.activity.as_ref() == Some(&perm)),
    )
    .await;

    // Answering the prompt changes the state, which clears the activity.
    hook(&mut ctl, pane, HookEvent::Working).await;
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.activity.is_none()),
    )
    .await;
}

async fn spawn_pane(ctl: &mut Connection, script: &str) -> PaneId {
    let ServerMsg::Spawned { pane } = ctl.request(&sh(script)).await.unwrap() else {
        panic!("expected Spawned")
    };
    pane
}

/// Finishes a turn in a new pane and returns it once the daemon has seen it.
async fn finish_turn(ctl: &mut Connection) -> PaneId {
    let pane = spawn_pane(ctl, "sleep 5").await;
    hook(ctl, pane, HookEvent::Working).await;
    hook(ctl, pane, HookEvent::Waiting).await;
    // The daemon watches the panes on a task of its own.
    tokio::time::sleep(Duration::from_millis(200)).await;
    pane
}

#[tokio::test(flavor = "multi_thread")]
async fn away_digest_reports_what_happened_while_detached() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let (first, welcome) = connect(&socket, ClientKind::Attach).await.unwrap();
    assert_eq!(welcome.away, None, "nobody had detached yet");
    drop(first);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let pane = finish_turn(&mut ctl).await;

    let (_first, welcome) = connect(&socket, ClientKind::Attach).await.unwrap();
    let away = welcome.away.expect("no digest after reattaching");
    assert_eq!(away.panes.len(), 1);
    assert_eq!(away.panes[0].id, pane);
    assert_eq!(away.panes[0].turns, 1);
    assert!(away.panes[0].waiting);

    let (_second, welcome) = connect(&socket, ClientKind::Attach).await.unwrap();
    assert_eq!(welcome.away, None, "a client was attached already");
}

#[tokio::test(flavor = "multi_thread")]
async fn away_digest_is_not_sent_on_the_first_attach() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    finish_turn(&mut ctl).await;

    let (_attach, welcome) = connect(&socket, ClientKind::Attach).await.unwrap();
    assert_eq!(welcome.away, None);
}

/// Sends a wait on its own connection and returns the pending reply.
fn start_wait(
    socket: &Path,
    pane: PaneId,
    until: Vec<WaitFor>,
    change: bool,
) -> tokio::task::JoinHandle<ServerMsg> {
    let socket = socket.to_path_buf();
    tokio::spawn(async move {
        let mut conn = control(&socket).await;
        let msg = ClientMsg::Wait {
            pane,
            until,
            change,
        };
        conn.request(&msg).await.unwrap()
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn wait_returns_when_hook_sets_waiting() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let pane = spawn_pane(&mut ctl, "sleep 5").await;
    hook(&mut ctl, pane, HookEvent::Working).await;

    let waiter = start_wait(&socket, pane, vec![WaitFor::Waiting], false);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!waiter.is_finished());
    hook(&mut ctl, pane, HookEvent::Waiting).await;

    let reply = tokio::time::timeout(Duration::from_secs(5), waiter)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(reply, ServerMsg::Waited(i) if i.state == AgentState::Waiting));
}

#[tokio::test(flavor = "multi_thread")]
async fn wait_change_ignores_initial_state() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let pane = spawn_pane(&mut ctl, "sleep 5").await;
    hook(&mut ctl, pane, HookEvent::Waiting).await;

    let waiter = start_wait(&socket, pane, vec![WaitFor::Waiting], true);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !waiter.is_finished(),
        "must not return on the initial state"
    );
    hook(&mut ctl, pane, HookEvent::Working).await;
    hook(&mut ctl, pane, HookEvent::Waiting).await;

    let reply = tokio::time::timeout(Duration::from_secs(5), waiter)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(reply, ServerMsg::Waited(i) if i.state == AgentState::Waiting));
}

#[tokio::test(flavor = "multi_thread")]
async fn wait_errors_when_pane_closes() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let pane = spawn_pane(&mut ctl, "sleep 5").await;
    hook(&mut ctl, pane, HookEvent::Working).await;

    let waiter = start_wait(&socket, pane, vec![WaitFor::Idle], false);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        ctl.request(&ClientMsg::Close { pane }).await.unwrap(),
        ServerMsg::Ok
    );
    let reply = tokio::time::timeout(Duration::from_secs(5), waiter)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(reply, ServerMsg::Error { .. }));

    let unknown = start_wait(&socket, PaneId(999), vec![WaitFor::Idle], false);
    let reply = tokio::time::timeout(Duration::from_secs(5), unknown)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(reply, ServerMsg::Error { .. }));
}

#[tokio::test(flavor = "multi_thread")]
async fn capture_returns_screen_text() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let pane = spawn_pane(&mut ctl, "echo hello-capture; sleep 5").await;

    let msg = ClientMsg::Capture {
        pane,
        scrollback: false,
    };
    let mut text = String::new();
    for _ in 0..100 {
        if let ServerMsg::Captured { text: t, .. } = ctl.request(&msg).await.unwrap() {
            text = t;
        }
        if text.contains("hello-capture") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(text.contains("hello-capture"), "got {text:?}");

    let missing = ClientMsg::Capture {
        pane: PaneId(999),
        scrollback: false,
    };
    assert!(matches!(
        ctl.request(&missing).await.unwrap(),
        ServerMsg::Error { .. }
    ));
}

fn sh_in(script: &str, workspace: WorkspaceId) -> ClientMsg {
    ClientMsg::Spawn(SpawnRequest {
        workspace: Some(workspace),
        command: vec!["sh".into(), "-c".into(), script.into()],
        cwd: Some("/".into()),
        ..SpawnRequest::profile("test")
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn workspaces_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("test.sock");
    let config = ServerConfig {
        socket_path: socket.clone(),
        agent_hooks: None,
        notifier: Notifier::Off,
        state_path: Some(dir.path().join("state/test.panes.json")),
        profiles: profile::builtin(),
        overlap_ignore: octo_core::default_ignore(),
        update_cache: None,
        web: None,
        push: None,
        awake: None,
    };

    let server = tokio::spawn(run(config.clone()));
    wait_for(&socket).await;
    let mut ctl = control(&socket).await;
    let ServerMsg::WorkspaceCreated { workspace } = ctl
        .request(&ClientMsg::CreateWorkspace {
            name: Some("second".into()),
            cwd: None,
        })
        .await
        .unwrap()
    else {
        panic!("expected WorkspaceCreated")
    };
    let ServerMsg::Spawned { .. } = ctl.request(&sh_in("sleep 30", workspace)).await.unwrap()
    else {
        panic!("expected Spawned")
    };
    assert_eq!(
        ctl.request(&ClientMsg::Shutdown).await.unwrap(),
        ServerMsg::Ok
    );
    server.await.unwrap().unwrap();

    tokio::spawn(run(config));
    wait_for(&socket).await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Panes(panes) = ctl.request(&ClientMsg::ListPanes).await.unwrap() else {
        panic!("expected Panes")
    };
    assert_eq!(panes.len(), 1, "panes: {panes:?}");
    assert_eq!(panes[0].workspace, WorkspaceId(2));
    let (_conn, welcome) = connect(&socket, ClientKind::Attach).await.unwrap();
    let workspaces = welcome.workspaces;
    let names: Vec<_> = workspaces.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(names, ["main", "second"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn close_workspace_removes_its_panes() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let ServerMsg::WorkspaceCreated { workspace } = ctl
        .request(&ClientMsg::CreateWorkspace {
            name: None,
            cwd: None,
        })
        .await
        .unwrap()
    else {
        panic!("expected WorkspaceCreated")
    };
    let ServerMsg::Spawned { .. } = ctl.request(&sh_in("sleep 30", workspace)).await.unwrap()
    else {
        panic!("expected Spawned")
    };
    assert_eq!(
        ctl.request(&ClientMsg::CloseWorkspace { workspace })
            .await
            .unwrap(),
        ServerMsg::Ok
    );
    let ServerMsg::Panes(panes) = ctl.request(&ClientMsg::ListPanes).await.unwrap() else {
        panic!("expected Panes")
    };
    assert!(panes.is_empty(), "panes: {panes:?}");
    // The last workspace cannot be closed.
    let reply = ctl
        .request(&ClientMsg::CloseWorkspace {
            workspace: WorkspaceId(1),
        })
        .await
        .unwrap();
    assert!(matches!(reply, ServerMsg::Error { .. }), "{reply:?}");
}

#[tokio::test]
async fn a_newer_release_sends_an_update_notice() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("test.sock");
    // Fresh, so the daemon answers from it without touching the network.
    let cache = dir.path().join("update.json");
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    std::fs::write(
        &cache,
        format!(r#"{{"checked_at":{now},"latest":"999.0.0"}}"#),
    )
    .unwrap();
    let config = ServerConfig {
        socket_path: socket.clone(),
        agent_hooks: None,
        notifier: Notifier::Off,
        state_path: None,
        profiles: profile::builtin(),
        overlap_ignore: octo_core::default_ignore(),
        update_cache: Some(cache),
        web: None,
        push: None,
        awake: None,
    };
    tokio::spawn(run(config));
    wait_for(&socket).await;

    // Once for a client present when the check finishes, once for a later one.
    for _ in 0..2 {
        let (mut conn, _welcome) = connect(&socket, ClientKind::Attach).await.unwrap();
        recv_until(
            &mut conn,
            |msg| matches!(msg, ServerMsg::UpdateAvailable { latest } if latest == "999.0.0"),
        )
        .await;
    }
}

/// Waits for connections to `address` to be refused. A process that another
/// test is starting holds the closed listener's socket until it execs.
async fn refused(address: &str) {
    let until = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect(address).await.is_ok() {
        assert!(Instant::now() < until, "{address} still accepts");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Sends one HTTP request line and returns the whole response.
async fn http(address: &str, line: &str) -> String {
    http_with(address, line, "").await
}

/// Like [`http`], with `headers` (each ending in `\r\n`) after `Host`.
async fn http_with(address: &str, line: &str, headers: &str) -> String {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let request = format!("{line}\r\nHost: x\r\n{headers}\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    reply
}

#[tokio::test(flavor = "multi_thread")]
async fn web_view_is_served_to_paired_devices_until_turned_off() {
    let (_dir, socket) = start(Notifier::Off, Some(false)).await;
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::Web(s) if !s.enabled),
    )
    .await;
    let mut ctl = control(&socket).await;
    let spawn = sh("echo web-$((40+2)); sleep 30");
    let ServerMsg::Spawned { pane } = ctl.request(&spawn).await.unwrap() else {
        panic!("not spawned");
    };
    capture_until(&mut ctl, pane, "web-42").await;

    let on = ClientMsg::SetWeb { enabled: true };
    let ServerMsg::Web(status) = ctl.request(&on).await.unwrap() else {
        panic!("no web status");
    };
    assert!(status.enabled, "{status:?}");
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::Web(s) if *s == status),
    )
    .await;
    let url = status.url.unwrap();
    let address = url
        .strip_prefix("http://")
        .and_then(|rest| rest.strip_suffix('/'))
        .unwrap();
    assert!(
        !url.contains('?'),
        "the address carries a credential: {url}"
    );

    // Nobody is paired yet, so nothing but the page is served.
    let denied = http(address, "GET /api/status HTTP/1.1").await;
    assert!(denied.starts_with("HTTP/1.1 403"), "{denied}");
    let page = http(address, "GET / HTTP/1.1").await;
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");

    let cookie = pair(&mut ctl, address, false).await;
    let listed = http_with(address, "GET /api/status HTTP/1.1", &cookie).await;
    assert!(listed.starts_with("HTTP/1.1 200"), "{listed}");
    let (_, body) = listed.split_once("\r\n\r\n").unwrap();
    let json: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(json["panes"][0]["id"], pane.0);
    assert_eq!(json["reply"], false);
    let line = format!("GET /api/panes/{pane}/tail HTTP/1.1");
    let tail = http_with(address, &line, &cookie).await;
    assert!(tail.contains("web-42"), "{tail}");
    let posted = http_with(address, "POST / HTTP/1.1", &cookie).await;
    assert!(posted.starts_with("HTTP/1.1 405"), "{posted}");
    // The query string is no credential any more.
    let old = http(address, "GET /api/status?t=anything HTTP/1.1").await;
    assert!(old.starts_with("HTTP/1.1 403"), "{old}");

    // The attached client sees the device, and revoking it ends its access.
    let seen = recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::Web(s) if s.devices.len() == 1 && s.pair.is_none()),
    )
    .await;
    let Some(ServerMsg::Web(seen)) = seen.last() else {
        panic!("not a web status");
    };
    assert!(!seen.devices[0].reply);
    let revoke = ClientMsg::WebRevoke { id: None };
    let ServerMsg::Web(after) = ctl.request(&revoke).await.unwrap() else {
        panic!("no web status");
    };
    assert!(after.devices.is_empty(), "{after:?}");
    let revoked = http_with(address, "GET /api/status HTTP/1.1", &cookie).await;
    assert!(revoked.starts_with("HTTP/1.1 403"), "{revoked}");

    // Asked by the attached client itself, which is answered too.
    attach
        .send(&ClientMsg::SetWeb { enabled: false })
        .await
        .unwrap();
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::Web(s) if !s.enabled),
    )
    .await;
    refused(address).await;
}

/// Pairs a device with the phone view at `address` the way a phone does, by
/// asking for a code and opening its address. The result is the `Cookie`
/// header line the device then sends.
async fn pair(ctl: &mut Connection, address: &str, reply: bool) -> String {
    let ServerMsg::Web(status) = ctl.request(&ClientMsg::WebPair { reply }).await.unwrap() else {
        panic!("no web status");
    };
    let code = status.pair.unwrap();
    assert_eq!(code.reply, reply);
    let path = code
        .url
        .strip_prefix(&format!("http://{address}"))
        .unwrap_or_else(|| panic!("{}", code.url));
    assert!(path.starts_with("/pair?c="), "{path}");
    let paired = http(address, &format!("GET {path} HTTP/1.1")).await;
    assert!(paired.starts_with("HTTP/1.1 303"), "{paired}");
    let (name, rest) = paired
        .split("Set-Cookie: ")
        .nth(1)
        .and_then(|rest| rest.split_once(';'))
        .unwrap();
    // A code works once.
    let again = http(address, &format!("GET {path} HTTP/1.1")).await;
    assert!(again.starts_with("HTTP/1.1 403"), "{again}");
    assert!(rest.contains("HttpOnly"), "{rest}");
    format!("Cookie: {name}\r\n")
}

/// Turns the phone view on and pairs a device that may reply; the address and
/// the device's `Cookie` header line.
async fn web_on(ctl: &mut Connection) -> (String, String) {
    let on = ClientMsg::SetWeb { enabled: true };
    let ServerMsg::Web(status) = ctl.request(&on).await.unwrap() else {
        panic!("no web status");
    };
    let url = status.url.unwrap();
    let address = url
        .strip_prefix("http://")
        .and_then(|rest| rest.strip_suffix('/'))
        .unwrap()
        .to_owned();
    let cookie = pair(ctl, &address, true).await;
    (address, cookie)
}

/// Posts an answer for `pane` and returns the whole response.
async fn post_reply(
    (address, cookie): &(String, String),
    pane: PaneId,
    with_header: bool,
    body: &serde_json::Value,
) -> String {
    let body = body.to_string();
    let header = if with_header {
        "X-Octo-Reply: 1\r\n"
    } else {
        ""
    };
    let request = format!(
        "POST /api/panes/{pane}/reply HTTP/1.1\r\nHost: x\r\n{cookie}\
         Content-Length: {}\r\n{header}\r\n{body}",
        body.len()
    );
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    reply
}

/// When the pane's state last changed, as the page is told.
async fn shown_since((address, cookie): &(String, String), pane: PaneId) -> u64 {
    let listed = http_with(address, "GET /api/status HTTP/1.1", cookie).await;
    let (_, body) = listed.split_once("\r\n\r\n").unwrap();
    let json: serde_json::Value = serde_json::from_str(body).unwrap();
    json["panes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == pane.0)
        .and_then(|p| p["state_since"].as_u64())
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn web_reply_reaches_the_agent_only_when_enabled() {
    let (_dir, socket) = start(Notifier::Off, Some(false)).await;
    let mut ctl = control(&socket).await;
    let web = web_on(&mut ctl).await;
    let answer = serde_json::json!({ "since": 0, "text": "hello" });
    let off = post_reply(&web, PaneId(1), true, &answer).await;
    assert!(off.starts_with("HTTP/1.1 404"), "{off}");

    let (_dir, socket) = start(Notifier::Off, Some(true)).await;
    let mut ctl = control(&socket).await;
    let web = web_on(&mut ctl).await;
    // An agent that takes pasted text and echoes it.
    let spawn = sh("printf '\\033[?2004hready\\n'; exec cat");
    let ServerMsg::Spawned { pane } = ctl.request(&spawn).await.unwrap() else {
        panic!("not spawned");
    };
    capture_until(&mut ctl, pane, "ready").await;
    let hook = ClientMsg::Hook {
        pane,
        event: Some(HookEvent::Waiting),
        session: None,
        activity: None,
        todo: None,
        subagent: None,
        transcript: None,
        file: None,
    };
    assert_eq!(ctl.request(&hook).await.unwrap(), ServerMsg::Ok);
    let since = shown_since(&web, pane).await;

    let good = serde_json::json!({ "since": since, "text": "from-the-phone" });
    let unmarked = post_reply(&web, pane, false, &good).await;
    assert!(unmarked.starts_with("HTTP/1.1 403"), "{unmarked}");
    let old = serde_json::json!({ "since": since - 1, "text": "too-late" });
    let stale = post_reply(&web, pane, true, &old).await;
    assert!(stale.starts_with("HTTP/1.1 409"), "{stale}");

    let shell = ClientMsg::Spawn(SpawnRequest::profile("shell"));
    let ServerMsg::Spawned { pane: shell } = ctl.request(&shell).await.unwrap() else {
        panic!("not spawned");
    };
    let to_shell =
        serde_json::json!({ "since": shown_since(&web, shell).await, "text": "echo no" });
    let refused = post_reply(&web, shell, true, &to_shell).await;
    assert!(refused.starts_with("HTTP/1.1 422"), "{refused}");
    assert!(refused.ends_with("a shell has no turns"), "{refused}");

    let sent = post_reply(&web, pane, true, &good).await;
    assert!(sent.starts_with("HTTP/1.1 204"), "{sent}");
    let screen = capture_until(&mut ctl, pane, "from-the-phone").await;
    assert!(!screen.contains("too-late"), "{screen}");
}

#[tokio::test(flavor = "multi_thread")]
async fn push_is_posted_when_a_pane_starts_waiting() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/topic", listener.local_addr().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("test.sock");
    let config = ServerConfig {
        socket_path: socket.clone(),
        agent_hooks: None,
        notifier: Notifier::Off,
        state_path: None,
        profiles: profile::builtin(),
        overlap_ignore: octo_core::default_ignore(),
        update_cache: None,
        web: None,
        push: Some(octo_server::PushConfig {
            url,
            token: None,
            delay: Duration::ZERO,
            actions: false,
        }),
        awake: None,
    };
    tokio::spawn(run(config));
    wait_for(&socket).await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Spawned { pane, .. } = ctl.request(&sh("sleep 30")).await.unwrap() else {
        panic!("expected Spawned")
    };
    hook(&mut ctl, pane, HookEvent::Waiting).await;

    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .expect("no push arrived")
        .unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut chunk = [0; 1024];
        while !raw.ends_with(b"waiting for you") {
            let n = stream.read(&mut chunk).await.unwrap();
            assert!(n > 0, "request cut short");
            raw.extend_from_slice(&chunk[..n]);
        }
    })
    .await
    .unwrap();
    stream
        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let request = String::from_utf8(raw).unwrap();
    assert!(request.starts_with("POST /topic HTTP/1.1\r\n"), "{request}");

    // Still the same wait, so nothing more is posted.
    hook(&mut ctl, pane, HookEvent::Waiting).await;
    let again = tokio::time::timeout(Duration::from_millis(500), listener.accept()).await;
    assert!(again.is_err(), "a second push arrived");
}

#[tokio::test(flavor = "multi_thread")]
async fn push_is_posted_for_a_wait_that_follows_a_brief_one() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/topic", listener.local_addr().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("test.sock");
    let config = ServerConfig {
        socket_path: socket.clone(),
        agent_hooks: None,
        notifier: Notifier::Off,
        state_path: None,
        profiles: profile::builtin(),
        overlap_ignore: octo_core::default_ignore(),
        update_cache: None,
        web: None,
        push: Some(octo_server::PushConfig {
            url,
            token: None,
            delay: Duration::from_secs(1),
            actions: false,
        }),
        awake: None,
    };
    tokio::spawn(run(config));
    wait_for(&socket).await;
    let mut ctl = control(&socket).await;
    let ServerMsg::Spawned { pane, .. } = ctl.request(&sh("sleep 30")).await.unwrap() else {
        panic!("expected Spawned")
    };
    // Over before the delay is up, so it is never pushed.
    hook(&mut ctl, pane, HookEvent::Waiting).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    hook(&mut ctl, pane, HookEvent::Working).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    hook(&mut ctl, pane, HookEvent::Waiting).await;

    tokio::time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .expect("no push for the second wait")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_brings_an_exited_pane_back_under_its_id() {
    let (_dir, socket) = start_server().await;
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();
    attach.send(&sh("exit 3")).await.unwrap();
    let mut pane = None;
    recv_until(&mut attach, |m| match m {
        ServerMsg::PaneAdded(info) | ServerMsg::PaneUpdated(info) if info.state.is_exited() => {
            pane = Some(info.id);
            true
        }
        _ => false,
    })
    .await;
    let pane = pane.unwrap();

    attach
        .send(&ClientMsg::Restart { pane, fresh: false })
        .await
        .unwrap();
    let mut added = false;
    let msgs = recv_until(&mut attach, |m| match m {
        ServerMsg::PaneAdded(info) => {
            added = info.id == pane;
            false
        }
        ServerMsg::Snapshot { pane: p, .. } => added && *p == pane,
        _ => false,
    })
    .await;
    assert!(
        !msgs
            .iter()
            .any(|m| matches!(m, ServerMsg::PaneRemoved { .. } | ServerMsg::Error { .. }))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn move_pane_reaches_clients() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let first = spawn_pane(&mut ctl, "sleep 5").await;
    let second = spawn_pane(&mut ctl, "sleep 5").await;
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();

    let msg = ClientMsg::MovePane {
        pane: second,
        to: first,
    };
    assert_eq!(ctl.request(&msg).await.unwrap(), ServerMsg::Ok);
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.id == second && i.order == first.0),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pin_pane_reaches_clients() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let pane = spawn_pane(&mut ctl, "sleep 5").await;
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();

    let msg = ClientMsg::PinPane { pane, pinned: true };
    assert_eq!(ctl.request(&msg).await.unwrap(), ServerMsg::Ok);
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::PaneUpdated(i) if i.id == pane && i.pinned),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn move_workspace_reaches_clients() {
    let (_dir, socket) = start_server().await;
    let mut ctl = control(&socket).await;
    let ServerMsg::WorkspaceCreated { workspace } = ctl
        .request(&ClientMsg::CreateWorkspace {
            name: Some("second".into()),
            cwd: None,
        })
        .await
        .unwrap()
    else {
        panic!("expected WorkspaceCreated")
    };
    let (mut attach, _) = connect(&socket, ClientKind::Attach).await.unwrap();

    let msg = ClientMsg::MoveWorkspace {
        workspace,
        to: WorkspaceId(1),
    };
    assert_eq!(ctl.request(&msg).await.unwrap(), ServerMsg::Ok);
    recv_until(
        &mut attach,
        |m| matches!(m, ServerMsg::WorkspaceUpdated(w) if w.id == workspace && w.order == 1),
    )
    .await;
    let (_conn, welcome) = connect(&socket, ClientKind::Attach).await.unwrap();
    let names: Vec<_> = welcome.workspaces.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(names, ["second", "main"]);
}
