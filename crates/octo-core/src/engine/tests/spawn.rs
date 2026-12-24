use super::*;
use std::path::Path;

use crate::engine::spawn::reports_only_turn_ends;
use crate::engine::spawn::resolve_command;
use crate::engine::spawn::runs_codex;
use crate::profile;

fn resolve_builtin(req: &SpawnRequest, agent_hooks: Option<&Path>) -> Vec<String> {
    resolve_command(req, &profile::builtin(), agent_hooks)
        .unwrap()
        .command
}

#[test]
fn configured_profile_is_listed_and_spawns_with_its_env() {
    let custom = AgentProfile {
        name: "custom".into(),
        command: vec![
            "sh".into(),
            "-c".into(),
            r#"printf '%s %s' "$OCTO_TEST_A" "$OCTO_TEST_B""#.into(),
        ],
        hooks: profile::AgentHooks::None,
        env: vec![
            ("OCTO_TEST_A".into(), "profile-a".into()),
            ("OCTO_TEST_B".into(), "profile-b".into()),
        ],
        prompt: profile::PromptMode::Typed,
    };
    let engine = Engine::new(EngineConfig {
        profiles: profile::merge(profile::builtin(), vec![custom]),
        ..EngineConfig::default()
    });
    assert_eq!(engine.profiles(), ["claude", "codex", "shell", "custom"]);

    let mut rx = engine.subscribe();
    let id = engine
        .spawn(SpawnRequest {
            env: vec![("OCTO_TEST_B".into(), "request-b".into())],
            ..SpawnRequest::profile("custom")
        })
        .unwrap();
    let mut text = String::new();
    wait_for(&mut rx, |ev| {
        text.push_str(&output_text(std::slice::from_ref(ev), id));
        text.contains("profile-a request-b")
    });
}

#[test]
fn resolve_command_adds_hooks_to_the_claude_profile() {
    let req = SpawnRequest::profile("claude");
    let command = resolve_builtin(&req, Some(Path::new("/usr/bin/octo")));
    assert_eq!(command.len(), 3);
    assert_eq!(command[..2], ["claude", "--settings"]);
    assert!(command[2].contains("'/usr/bin/octo' hook Stop"));
}

#[test]
fn resolve_command_without_hooks_is_the_profile_command() {
    let req = SpawnRequest::profile("claude");
    assert_eq!(resolve_builtin(&req, None), ["claude"]);
}

#[test]
fn resolve_command_leaves_a_custom_command_alone() {
    let req = SpawnRequest {
        command: vec!["claude".into(), "--resume".into()],
        ..SpawnRequest::profile("claude")
    };
    let command = resolve_builtin(&req, Some(Path::new("/usr/bin/octo")));
    assert_eq!(command, req.command);
}

#[test]
fn resolve_command_adds_the_codex_hooks_before_the_prompt() {
    let req = SpawnRequest {
        prompt: Some("fix it".into()),
        ..SpawnRequest::profile("codex")
    };
    let octo = Path::new("/usr/bin/octo");
    let mut expected = vec!["codex".to_owned()];
    expected.extend(profile::hook_args(profile::AgentHooks::Codex, octo, None));
    expected.extend(["--".to_owned(), "fix it".to_owned()]);
    assert_eq!(resolve_builtin(&req, Some(octo)), expected);
}

#[test]
fn prompt_is_an_argument_for_claude_after_the_hook_args() {
    let req = SpawnRequest {
        prompt: Some("-fix it".into()),
        ..SpawnRequest::profile("claude")
    };
    let resolved =
        resolve_command(&req, &profile::builtin(), Some(Path::new("/usr/bin/octo"))).unwrap();
    assert_eq!(resolved.command[..2], ["claude", "--settings"]);
    assert_eq!(resolved.command[3..], ["--", "-fix it"]);
    assert_eq!(resolved.typed, None);
}

#[test]
fn prompt_is_typed_for_a_custom_command_and_for_typed_profiles() {
    let custom = SpawnRequest {
        command: vec!["claude".into(), "--resume".into()],
        prompt: Some("go".into()),
        ..SpawnRequest::profile("claude")
    };
    let resolved = resolve_command(&custom, &profile::builtin(), None).unwrap();
    assert_eq!(resolved.command, custom.command);
    assert_eq!(resolved.typed.as_deref(), Some(b"go\r".as_slice()));

    let shell = SpawnRequest {
        prompt: Some("ls".into()),
        ..SpawnRequest::profile("shell")
    };
    let resolved = resolve_command(&shell, &profile::builtin(), None).unwrap();
    assert_eq!(resolved.command.len(), 1);
    assert_eq!(resolved.typed.as_deref(), Some(b"ls\r".as_slice()));
}

#[test]
fn empty_prompt_counts_as_none() {
    let req = SpawnRequest {
        prompt: Some(String::new()),
        ..SpawnRequest::profile("claude")
    };
    let resolved = resolve_command(&req, &profile::builtin(), None).unwrap();
    assert_eq!(resolved.command, ["claude"]);
    assert_eq!(resolved.typed, None);
}

#[test]
fn typed_prompt_reaches_the_pane_and_is_not_saved() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine
        .spawn(SpawnRequest {
            command: vec!["sh".into()],
            prompt: Some("echo hi$((1+1))".into()),
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let mut text = String::new();
    wait_for(&mut rx, |ev| {
        text.push_str(&output_text(std::slice::from_ref(ev), id));
        text.contains("hi2")
    });
    let (_, saved) = engine.saved();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].command, ["sh"]);
    assert!(!format!("{saved:?}").contains("echo hi"));
}

#[test]
fn spawn_into_workspace_uses_its_cwd() {
    let engine = Engine::new(EngineConfig::default());
    let ws = engine.create_workspace(Some("api".into()), Some("/tmp".into()));
    let id = engine
        .spawn(SpawnRequest {
            workspace: Some(ws),
            ..sh("sleep 5")
        })
        .unwrap();
    let info = engine.panes().into_iter().find(|p| p.id == id).unwrap();
    assert_eq!(info.workspace, ws);
    assert_eq!(info.cwd.as_deref(), Some("/tmp"));
    // The request's cwd wins over the workspace's.
    let id = engine
        .spawn(SpawnRequest {
            workspace: Some(ws),
            cwd: Some("/".into()),
            ..sh("sleep 5")
        })
        .unwrap();
    let info = engine.panes().into_iter().find(|p| p.id == id).unwrap();
    assert_eq!(info.cwd.as_deref(), Some("/"));
    // No workspace means the lowest id.
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let info = engine.panes().into_iter().find(|p| p.id == id).unwrap();
    assert_eq!(info.workspace, WorkspaceId(1));
    let unknown = SpawnRequest {
        workspace: Some(WorkspaceId(99)),
        ..sh("true")
    };
    assert!(matches!(
        engine.spawn(unknown),
        Err(CoreError::NoSuchWorkspace(_))
    ));
    engine.shutdown();
}

#[test]
fn spawn_in_a_missing_folder_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let gone = tmp.path().join("gone").to_string_lossy().into_owned();
    let engine = Engine::new(EngineConfig::default());
    for worktree in [false, true] {
        let request = SpawnRequest {
            cwd: Some(gone.clone()),
            worktree,
            ..sh("sleep 5")
        };
        let error = engine.spawn(request).unwrap_err();
        assert_eq!(error.to_string(), format!("no such folder: {gone}"));
    }
    assert!(engine.panes().is_empty());
}

#[test]
fn codex_panes_are_the_ones_that_only_report_turn_ends() {
    let judge = |profile: &str, command: &[&str], hooks: bool| {
        let req = SpawnRequest {
            command: command.iter().map(|s| (*s).to_owned()).collect(),
            ..SpawnRequest::profile(profile)
        };
        let profiles = profile::builtin();
        let octo = hooks.then(|| Path::new("/usr/bin/octo"));
        let command = resolve_command(&req, &profiles, octo).unwrap().command;
        (
            runs_codex(&profiles, &req, &command),
            reports_only_turn_ends(&profiles, &req, &command, hooks),
        )
    };
    let by_hand: &[&str] = &["/opt/bin/codex", "-c", "model=x"];
    for hooks in [false, true] {
        // A custom command gets no hooks.
        assert_eq!(judge("shell", by_hand, hooks), (true, true));
        assert_eq!(judge("codex", &["claude"], hooks), (false, false));
        assert_eq!(judge("claude", &[], hooks), (false, false));
        assert_eq!(judge("shell", &[], hooks), (false, false));
    }
    assert_eq!(judge("codex", &[], false), (true, true));
    // With hooks it says more, but its dialogs are still looked for.
    assert_eq!(judge("codex", &[], true), (true, false));
}

#[test]
fn close_reports_what_it_kept() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());

    let dirty = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let path = engine.panes()[0].cwd.clone().ok_or("no cwd")?;
    std::fs::write(PathBuf::from(&path).join("notes.txt"), "work")?;
    assert_eq!(
        engine.close(dirty)?,
        Some(format!("kept worktree {path} (uncommitted changes)"))
    );

    let committed = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let path = engine.panes()[0].cwd.clone().ok_or("no cwd")?;
    crate::worktree::tests::run(
        path.as_ref(),
        &["commit", "--quiet", "--allow-empty", "-m", "work"],
    )?;
    assert_eq!(
        engine.close(committed)?,
        Some("kept branch octo/test-2 (has commits)".to_string())
    );
    Ok(())
}

#[test]
fn failed_spawn_removes_the_worktree() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    let req = SpawnRequest {
        command: vec!["/nonexistent/program".into()],
        ..in_worktree(repo.path(), "")
    };

    assert!(matches!(engine.spawn(req), Err(CoreError::Pty(_))));

    assert!(!repo.path().join(".octo/worktrees/test").exists());
    let branches = crate::worktree::tests::run(repo.path(), &["branch", "--list", "octo/*"])?;
    assert_eq!(branches, "");
    Ok(())
}

/// A repository whose checkouts take until the file `go` appears next to
/// `started`, which says that one has begun.
fn slow_repo() -> Result<(tempfile::TempDir, PathBuf, PathBuf), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    let repo = crate::worktree::tests::repo()?;
    let git_dir = repo.path().join(".git");
    let (started, go) = (git_dir.join("started"), git_dir.join("go"));
    let hook = git_dir.join("hooks/post-checkout");
    std::fs::create_dir_all(git_dir.join("hooks"))?;
    let script = format!(
        "#!/bin/sh\ntouch '{}'\nn=0\n\
             while [ ! -e '{}' ] && [ $n -lt 1000 ]; do sleep 0.01; n=$((n + 1)); done\n",
        started.display(),
        go.display()
    );
    std::fs::write(&hook, script)?;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))?;
    Ok((repo, started, go))
}

fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.exists() {
        assert!(Instant::now() < deadline, "no {}", path.display());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_slow_checkout_does_not_lock_the_workspaces() -> TestResult {
    let (repo, started, go) = slow_repo()?;
    let engine = Engine::new(EngineConfig::default());
    let spawning = {
        let (engine, req) = (engine.clone(), in_worktree(repo.path(), "sleep 5"));
        std::thread::spawn(move || engine.spawn(req))
    };
    wait_for_file(&started);

    let (tx, rx) = std::sync::mpsc::channel();
    let other = engine.clone();
    std::thread::spawn(move || {
        other.create_workspace(None, None);
        tx.send((other.workspaces().len(), other.spawn(sh("sleep 5"))))
    });
    let (workspaces, spawned) = rx.recv_timeout(Duration::from_secs(5))?;
    assert_eq!(workspaces, 2);
    spawned?;
    assert!(!spawning.is_finished());

    std::fs::write(&go, "")?;
    spawning.join().unwrap()?;
    assert_eq!(engine.panes().len(), 2);
    engine.shutdown();
    Ok(())
}

#[test]
fn a_workspace_closed_during_the_checkout_leaves_nothing_behind() -> TestResult {
    let (repo, started, go) = slow_repo()?;
    let engine = Engine::new(EngineConfig::default());
    let workspace = engine.create_workspace(None, None);
    let spawning = {
        let engine = engine.clone();
        let req = SpawnRequest {
            workspace: Some(workspace),
            ..in_worktree(repo.path(), "sleep 5")
        };
        std::thread::spawn(move || engine.spawn(req))
    };
    wait_for_file(&started);
    engine.close_workspace(workspace)?;
    std::fs::write(&go, "")?;

    let result = spawning.join().unwrap();
    assert!(matches!(result, Err(CoreError::NoSuchWorkspace(_))));
    assert!(engine.panes().is_empty());
    assert!(!repo.path().join(".octo/worktrees/test").exists());
    let branches = crate::worktree::tests::run(repo.path(), &["branch", "--list", "octo/*"])?;
    assert_eq!(branches, "");
    Ok(())
}

#[test]
fn worktree_outside_a_repository_is_an_error() -> TestResult {
    let dir = tempfile::tempdir()?;
    let engine = Engine::new(EngineConfig::default());

    let result = engine.spawn(in_worktree(dir.path(), "sleep 5"));

    assert!(matches!(result, Err(CoreError::Worktree(_))));
    assert!(engine.panes().is_empty());
    Ok(())
}

#[test]
fn unknown_profile_is_an_error() {
    let engine = Engine::new(EngineConfig::default());
    let err = engine.spawn(SpawnRequest::profile("nope")).unwrap_err();
    assert!(matches!(err, CoreError::UnknownProfile(_)));
}
