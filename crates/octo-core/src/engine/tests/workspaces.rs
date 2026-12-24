use super::*;

#[test]
fn close_workspace_kills_its_panes() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let ws = engine.create_workspace(None, None);
    assert_eq!(engine.workspaces().len(), 2);
    let kept = engine.spawn(sh("sleep 5")).unwrap();
    let doomed = engine
        .spawn(SpawnRequest {
            workspace: Some(ws),
            ..sh("sleep 5")
        })
        .unwrap();
    engine.close_workspace(ws).unwrap();
    let ids: Vec<PaneId> = engine.panes().iter().map(|p| p.id).collect();
    assert_eq!(ids, [kept]);
    assert_eq!(engine.workspaces().len(), 1);
    let seen = wait_for(
        &mut rx,
        |e| matches!(e, EngineEvent::PaneRemoved(p) if *p == doomed),
    );
    assert!(
        seen.iter()
            .any(|e| matches!(e, EngineEvent::WorkspaceRemoved(w) if *w == ws))
    );
    engine.shutdown();
}

#[test]
fn cannot_close_last_workspace() {
    let engine = Engine::new(EngineConfig::default());
    assert!(matches!(
        engine.close_workspace(WorkspaceId(1)),
        Err(CoreError::LastWorkspace)
    ));
    assert!(matches!(
        engine.close_workspace(WorkspaceId(9)),
        Err(CoreError::NoSuchWorkspace(_))
    ));
    engine.rename_workspace(WorkspaceId(1), "x".into()).unwrap();
    assert_eq!(engine.workspaces()[0].name, "x");
}

#[test]
#[cfg(target_os = "linux")]
fn shell_folder_is_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let dir = dir.to_str().unwrap();
    let engine = Engine::new(EngineConfig::default());
    let start = SpawnRequest {
        cwd: Some("/".into()),
        ..SpawnRequest::profile("shell")
    };
    let shell = engine.spawn(start).unwrap();
    let agent = engine
        .spawn(SpawnRequest {
            cwd: Some("/".into()),
            ..sh("cd /tmp && sleep 5")
        })
        .unwrap();
    engine
        .write(shell, format!("cd '{dir}'\r").into_bytes())
        .unwrap();
    let cwd = |id| {
        let pane = engine.panes().into_iter().find(|p| p.id == id);
        pane.and_then(|p| p.cwd)
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while cwd(shell).as_deref() != Some(dir) {
        assert!(Instant::now() < deadline, "shell is in {:?}", cwd(shell));
        std::thread::sleep(Duration::from_millis(20));
        engine.tick(Instant::now());
    }
    assert_eq!(cwd(agent).as_deref(), Some("/"));
    let (_, saved) = engine.saved();
    assert_eq!(saved[0].cwd.as_deref(), Some(dir));
    engine.shutdown();
}

#[test]
#[cfg(target_os = "linux")]
fn workspace_name_follows_the_project() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let repo = |name: &str| {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        dir.to_str().unwrap().to_string()
    };
    let (api, web, other_api) = (repo("api"), repo("web"), repo("old/api"));
    let engine = Engine::new(EngineConfig::default());
    let name = |engine: &Engine, id| {
        let found = engine.workspaces().into_iter().find(|w| w.id == id);
        found.map(|w| w.name).unwrap()
    };
    let start = |engine: &Engine, workspace, cwd: &str, profile: &str| {
        let request = SpawnRequest {
            workspace: Some(workspace),
            cwd: Some(cwd.into()),
            ..SpawnRequest::profile(profile)
        };
        engine.spawn(request).unwrap()
    };

    // `main` was named, so it stays.
    start(&engine, WorkspaceId(1), &api, "shell");
    assert_eq!(name(&engine, WorkspaceId(1)), "main");

    let first = engine.create_workspace(None, None);
    let shell = start(&engine, first, &api, "shell");
    assert_eq!(name(&engine, first), "api");
    // Another pane in another project doesn't take over.
    start(&engine, first, &web, "shell");
    assert_eq!(name(&engine, first), "api");

    // A name already taken gets a number.
    let second = engine.create_workspace(None, None);
    start(&engine, second, &other_api, "shell");
    assert_eq!(name(&engine, second), "api-2");

    // A shell's `cd` renames.
    engine
        .write(shell, format!("cd '{web}'\r").into_bytes())
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while name(&engine, first) != "web" {
        assert!(Instant::now() < deadline, "still {}", name(&engine, first));
        std::thread::sleep(Duration::from_millis(20));
        engine.tick(Instant::now());
    }

    engine.rename_workspace(second, "mine".into()).unwrap();
    start(&engine, second, &web, "shell");
    assert_eq!(name(&engine, second), "mine");

    let (saved, _) = engine.saved();
    let auto: Vec<bool> = saved.iter().map(|w| w.auto_named).collect();
    assert_eq!(auto, [false, true, false]);
    let restored = Engine::new(EngineConfig::default());
    restored.restore_workspaces(&saved);
    assert_eq!(restored.saved().0, saved);
    engine.shutdown();
}

/// The workspace ids, in the user's order.
fn workspace_order(engine: &Engine) -> Vec<WorkspaceId> {
    engine.workspaces().into_iter().map(|w| w.id).collect()
}

fn three_workspaces(engine: &Engine) -> [WorkspaceId; 3] {
    let b = engine.create_workspace(Some("b".into()), None);
    let c = engine.create_workspace(Some("c".into()), None);
    [WorkspaceId(1), b, c]
}

#[test]
fn move_workspace_left_and_right() {
    let engine = Engine::new(EngineConfig::default());
    let [a, b, c] = three_workspaces(&engine);
    engine.move_workspace(a, c).unwrap();
    assert_eq!(workspace_order(&engine), [b, c, a]);
    engine.move_workspace(a, b).unwrap();
    assert_eq!(workspace_order(&engine), [a, b, c]);
    engine.move_workspace(b, b).unwrap();
    assert_eq!(workspace_order(&engine), [a, b, c]);
    let unknown = WorkspaceId(999);
    for (from, to) in [(a, unknown), (unknown, a), (unknown, unknown)] {
        assert!(matches!(
            engine.move_workspace(from, to),
            Err(CoreError::NoSuchWorkspace(_))
        ));
    }
}

#[test]
fn move_workspace_order_is_saved() {
    let engine = Engine::new(EngineConfig::default());
    let [a, _, c] = three_workspaces(&engine);
    let pane = engine
        .spawn(SpawnRequest {
            workspace: Some(c),
            ..sh("sleep 5")
        })
        .unwrap();
    engine.rename_pane(pane, "in c".into()).unwrap();
    engine.move_workspace(c, a).unwrap();
    let (workspaces, panes) = engine.saved();
    let names: Vec<&str> = workspaces.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(names, ["c", "main", "b"]);
    assert_eq!(workspaces[panes[0].workspace].name, "c");
    engine.shutdown();
}

#[test]
fn move_workspace_keeps_new_ones_last() {
    let engine = Engine::new(EngineConfig::default());
    let [a, b, c] = three_workspaces(&engine);
    engine.move_workspace(c, a).unwrap();
    let d = engine.create_workspace(None, None);
    assert_eq!(workspace_order(&engine), [c, a, b, d]);
}

#[test]
fn move_workspace_sets_the_default() {
    let engine = Engine::new(EngineConfig::default());
    let [a, _, c] = three_workspaces(&engine);
    engine.move_workspace(c, a).unwrap();
    let pane = engine.spawn(sh("sleep 5")).unwrap();
    let info = engine.panes().into_iter().find(|p| p.id == pane).unwrap();
    assert_eq!(info.workspace, c);
    engine.shutdown();
}
