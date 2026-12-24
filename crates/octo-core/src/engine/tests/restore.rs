use super::*;
use std::path::Path;

use octo_protocol::HookEvent;

use crate::engine::restore::resume_command;
use crate::manifest::{SavedPane, SavedWorkspace};
use crate::profile;

#[test]
fn restore_resumes_a_custom_codex_command_with_config_overrides() {
    let resume = |args: &[&str]| {
        let command: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        let saved = SavedPane {
            name: "codex".into(),
            profile: "codex".into(),
            command: command.clone(),
            cwd: None,
            worktree: None,
            agent_session: Some("abc".into()),
            workspace: 0,
            pr: None,
            issue: None,
            pinned: false,
        };
        resume_command(&saved, &profile::builtin(), &command)
    };
    assert_eq!(resume(&["codex", "-c", "model=x"]), ["resume", "abc"]);
    assert!(resume(&["codex", "resume", "other"]).is_empty());
}

#[test]
fn restore_workspaces_replaces_main_and_saved_indexes_them() {
    let engine = Engine::new(EngineConfig::default());
    assert_eq!(engine.restore_workspaces(&[]), [WorkspaceId(1)]);
    let saved = [
        SavedWorkspace {
            name: "a".into(),
            cwd: None,
            auto_named: false,
        },
        SavedWorkspace {
            name: "b".into(),
            cwd: Some("/tmp".into()),
            auto_named: false,
        },
    ];
    let ids = engine.restore_workspaces(&saved);
    assert_eq!(ids, [WorkspaceId(1), WorkspaceId(2)]);
    assert_eq!(engine.create_workspace(None, None), WorkspaceId(3));
    engine
        .spawn(SpawnRequest {
            workspace: Some(ids[1]),
            ..sh("sleep 5")
        })
        .unwrap();
    let (workspaces, panes) = engine.saved();
    assert_eq!(workspaces[..2], saved);
    assert_eq!(panes[0].workspace, 1);
    engine.shutdown();
}

#[test]
fn shutdown_leaves_worktrees_in_place() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    engine.spawn(in_worktree(repo.path(), "sleep 5"))?;

    engine.shutdown();

    assert!(engine.panes().is_empty());
    assert!(repo.path().join(".octo/worktrees/test").exists());
    Ok(())
}

#[test]
fn restore_brings_a_worktree_pane_back() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    engine.hook(id, HookEvent::Idle, Some("abc".into()), None)?;
    let before = engine.panes().remove(0);
    assert!(!before.restored);
    let (_, saved) = engine.saved();
    engine.shutdown();

    let engine = Engine::new(EngineConfig::default());
    engine.restore(&saved[0], WorkspaceId(1))?;

    let after = engine.panes().remove(0);
    assert!(after.restored);
    assert_eq!(
        (after.name, after.cwd, after.branch, after.command),
        (before.name, before.cwd, before.branch, before.command)
    );
    // Saving again loses nothing, including the conversation id.
    assert_eq!(engine.saved().1, saved);
    engine.shutdown();
    Ok(())
}

/// A saved `claude` pane that runs `script` as its `claude` program.
fn saved_claude(dir: &Path, script: &str) -> Result<SavedPane, std::io::Error> {
    use std::os::unix::fs::PermissionsExt;
    let program = dir.join("claude");
    std::fs::write(&program, format!("#!/bin/sh\n{script}\n"))?;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
    Ok(SavedPane {
        name: "claude".into(),
        profile: "claude".into(),
        command: vec![program.to_string_lossy().into_owned()],
        cwd: None,
        worktree: None,
        agent_session: Some("abc".into()),
        workspace: 0,
        pr: None,
        issue: None,
        pinned: false,
    })
}

#[test]
fn restore_resumes_the_conversation() -> TestResult {
    let dir = tempfile::tempdir()?;
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();

    engine.restore(
        &saved_claude(dir.path(), "echo \"args:$*\"; sleep 5")?,
        WorkspaceId(1),
    )?;

    let mut text = String::new();
    wait_for(&mut rx, |ev| {
        if let EngineEvent::Output { data, .. } = ev {
            text.push_str(&String::from_utf8_lossy(data));
        }
        text.contains("args:--resume abc")
    });
    engine.shutdown();
    Ok(())
}

#[test]
fn failed_resume_restarts_in_place() -> TestResult {
    let dir = tempfile::tempdir()?;
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let script = "[ \"$1\" = --resume ] && exit 1; echo fresh; sleep 5";

    let first = engine.restore(&saved_claude(dir.path(), script)?, WorkspaceId(1))?;

    let mut text = String::new();
    wait_for(&mut rx, |ev| {
        if let EngineEvent::Output { data, .. } = ev {
            text.push_str(&String::from_utf8_lossy(data));
        }
        text.contains("fresh")
    });
    let panes = engine.panes();
    assert_eq!(panes.len(), 1);
    assert_eq!(panes[0].id, first);
    assert!(panes[0].restored);
    assert_eq!(engine.saved().1[0].agent_session, None);
    engine.shutdown();
    Ok(())
}

fn wait_for_exit(rx: &mut broadcast::Receiver<EngineEvent>) -> Vec<EngineEvent> {
    wait_for(
        rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
    )
}

#[test]
fn restart_keeps_id_name_and_worktree() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine.spawn(in_worktree(repo.path(), "exit 3"))?;
    wait_for_exit(&mut rx);
    engine.rename_pane(id, "mine".into())?;
    let before = engine.panes().remove(0);
    while rx.try_recv().is_ok() {}

    engine.restart(id, false)?;

    let events = wait_for_exit(&mut rx);
    assert!(
        !events
            .iter()
            .any(|ev| matches!(ev, EngineEvent::PaneRemoved(_)))
    );
    assert!(matches!(&events[0], EngineEvent::PaneAdded(info) if info.id == id));
    let after = engine.panes().remove(0);
    assert_eq!(
        (after.id, after.name, after.workspace),
        (before.id, before.name, before.workspace)
    );
    assert_eq!((after.cwd, after.branch), (before.cwd, before.branch));
    engine.shutdown();
    Ok(())
}

#[test]
fn restart_resumes_the_conversation() -> TestResult {
    let dir = tempfile::tempdir()?;
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let saved = saved_claude(dir.path(), "echo \"args:$*\"")?;
    let id = engine.restore(&saved, WorkspaceId(1))?;
    wait_for_exit(&mut rx);

    engine.restart(id, false)?;

    wait_for_output(&mut rx, "args:--resume abc");
    engine.shutdown();
    Ok(())
}

#[test]
fn restart_fresh_skips_resume() -> TestResult {
    let dir = tempfile::tempdir()?;
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let saved = saved_claude(dir.path(), "echo \"args:$*.\"")?;
    let id = engine.restore(&saved, WorkspaceId(1))?;
    wait_for_exit(&mut rx);

    engine.restart(id, true)?;

    wait_for_output(&mut rx, "args:.");
    assert_eq!(engine.saved().1[0].agent_session, None);
    engine.shutdown();
    Ok(())
}

#[test]
fn restart_refuses_a_running_pane() -> TestResult {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5"))?;

    let running = engine.restart(id, false);
    let missing = engine.restart(PaneId(99), false);

    assert!(matches!(running, Err(CoreError::NotExited(_))));
    assert!(matches!(missing, Err(CoreError::NoSuchPane(_))));
    assert_eq!(engine.panes().len(), 1);
    engine.shutdown();
    Ok(())
}

#[test]
fn failed_restart_keeps_the_exited_pane() -> TestResult {
    let dir = tempfile::tempdir()?;
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let saved = saved_claude(dir.path(), "exit 0")?;
    let id = engine.restore(&saved, WorkspaceId(1))?;
    wait_for_exit(&mut rx);
    std::fs::remove_file(&saved.command[0])?;

    let result = engine.restart(id, false);

    assert!(matches!(result, Err(CoreError::Pty(_))));
    let info = engine.panes().remove(0);
    assert_eq!(info.id, id);
    assert!(info.state.is_exited());
    engine.shutdown();
    Ok(())
}

#[test]
fn restart_keeps_the_pane_size() -> TestResult {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine.spawn(sh("exit 3"))?;
    wait_for_exit(&mut rx);
    let size = Size { rows: 10, cols: 30 };
    engine.resize(Size::DEFAULT, &[PaneSize { pane: id, size }]);

    engine.restart(id, false)?;

    assert_eq!(engine.snapshot(id).ok_or("no snapshot")?.size, size);
    engine.shutdown();
    Ok(())
}

#[test]
fn restart_continues_seq() -> TestResult {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine.spawn(sh("echo hello"))?;
    wait_for_exit(&mut rx);
    let before = engine.snapshot(id).ok_or("no snapshot")?.seq;

    engine.restart(id, false)?;

    let events = wait_for(&mut rx, |ev| matches!(ev, EngineEvent::Output { .. }));
    assert!(matches!(
        events.last(),
        Some(EngineEvent::Output { seq, .. }) if *seq > before
    ));
    engine.shutdown();
    Ok(())
}

#[test]
fn restore_fails_without_the_branch() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let (_, saved) = engine.saved();
    engine.discard(id)?;

    let result = engine.restore(&saved[0], WorkspaceId(1));

    assert!(matches!(result, Err(CoreError::Worktree(_))));
    assert!(engine.panes().is_empty());
    Ok(())
}

#[test]
fn restore_orphans_opens_a_shell_in_each_unknown_worktree() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let saved = engine.saved().1.remove(0).worktree.ok_or("no worktree")?;
    engine.shutdown();
    let repos = std::slice::from_ref(&saved.repo);

    let known = std::slice::from_ref(&saved.path);
    assert!(engine.restore_orphans(repos, known).is_empty());
    let results = engine.restore_orphans(repos, &[]);

    assert!(matches!(results[..], [Ok(_)]));
    let info = engine.panes().remove(0);
    assert_eq!(info.name, "test");
    assert_eq!(info.branch.as_deref(), Some("octo/test"));
    assert!(info.restored);
    engine.shutdown();
    Ok(())
}
