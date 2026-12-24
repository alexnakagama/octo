use super::*;
use octo_protocol::AgentState;

#[test]
fn concurrent_changes_are_published_in_order() {
    const THREADS: usize = 8;
    const PROMPTS: usize = 50;
    let engine = Engine::new(EngineConfig::default());
    // It never accepts a paste, so the queue only grows.
    let pane = engine.spawn(sh("sleep 30")).unwrap();
    let mut events = engine.subscribe();
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                for _ in 0..PROMPTS {
                    engine.queue(pane, "hi".to_owned()).unwrap();
                }
            });
        }
    });
    let mut last = 0;
    while let Ok(event) = events.try_recv() {
        if let EngineEvent::PaneUpdated(info) = event {
            let queued = info.queued.len();
            assert!(queued >= last, "{queued} prompts published after {last}");
            last = queued;
        }
    }
    assert_eq!(last, THREADS * PROMPTS);
    engine.shutdown();
}

#[test]
fn spawns_and_reports_output_and_exit() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine.spawn(sh("printf hello; exit 3")).unwrap();
    let events = wait_for(
        &mut rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
    );
    assert!(matches!(events[0], EngineEvent::PaneAdded(ref i) if i.id == id));
    assert!(output_text(&events, id).contains("hello"));
    assert_eq!(
        engine.panes()[0].state,
        AgentState::Exited { code: Some(3) }
    );
}

#[test]
fn styled_tail_carries_colors() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine
        .spawn(sh(r"printf '\033[31mred\033[0m'; sleep 5"))
        .unwrap();
    let mut text = String::new();
    wait_for(&mut rx, |ev| {
        if let EngineEvent::Output { data, .. } = ev {
            text.push_str(&String::from_utf8_lossy(data));
        }
        text.contains("red")
    });
    let lines = engine.styled_tail(id, 10).unwrap();
    assert_eq!(lines[0][0].text, "red");
    assert_eq!(lines[0][0].fg, crate::term::Color::Idx(1));
    assert!(engine.styled_tail(PaneId(999), 10).is_none());
}

#[test]
fn resize_emits_snapshot_with_new_size() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let mut rx = engine.subscribe();
    let size = Size {
        rows: 40,
        cols: 100,
    };
    engine.resize(size, &[PaneSize { pane: id, size }]);
    let events = wait_for(&mut rx, |ev| matches!(ev, EngineEvent::Snapshot(_)));
    let Some(EngineEvent::Snapshot(snap)) = events.last() else {
        unreachable!()
    };
    assert_eq!((snap.pane, snap.size), (id, size));
    engine.shutdown();
}

#[test]
fn resize_leaves_unlisted_panes_alone() {
    let engine = Engine::new(EngineConfig::default());
    let a = engine.spawn(sh("sleep 5")).unwrap();
    let b = engine.spawn(sh("sleep 5")).unwrap();
    let size = Size { rows: 10, cols: 30 };
    let default = Size {
        rows: 40,
        cols: 100,
    };
    engine.resize(default, &[PaneSize { pane: a, size }]);
    let size_of = |id| lock(&engine.pane(id).unwrap().state).emulator.size();
    assert_eq!(size_of(a), size);
    assert_eq!(size_of(b), Size::DEFAULT);
    assert_eq!(engine.size(), default);
    engine.shutdown();
}

#[test]
fn rename_pane_updates_info_and_saved() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine.spawn(sh("sleep 5")).unwrap();
    engine.rename_pane(id, "  reviewer  ".into()).unwrap();
    assert_eq!(engine.panes()[0].name, "reviewer");
    assert_eq!(engine.saved().1[0].name, "reviewer");
    let events = wait_for(
        &mut rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.name == "reviewer"),
    );
    assert!(!events.is_empty());
    assert!(matches!(
        engine.rename_pane(PaneId(999), "x".into()),
        Err(CoreError::NoSuchPane(_))
    ));
    engine.shutdown();
}

#[test]
fn rename_pane_rejects_empty() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    let before = engine.panes()[0].name.clone();
    assert!(matches!(
        engine.rename_pane(id, "   ".into()),
        Err(CoreError::EmptyName)
    ));
    assert_eq!(engine.panes()[0].name, before);
    engine.shutdown();
}

#[test]
fn pin_pane_updates_info_and_saved() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine.spawn(sh("sleep 5")).unwrap();
    assert!(!engine.panes()[0].pinned);
    engine.pin_pane(id, true).unwrap();
    assert!(engine.panes()[0].pinned);
    assert!(engine.saved().1[0].pinned);
    let events = wait_for(
        &mut rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.pinned),
    );
    assert!(!events.is_empty());
    engine.pin_pane(id, false).unwrap();
    assert!(!engine.panes()[0].pinned);
    assert!(!engine.saved().1[0].pinned);
    assert!(matches!(
        engine.pin_pane(PaneId(999), true),
        Err(CoreError::NoSuchPane(_))
    ));
    engine.shutdown();
}

#[test]
fn pin_pane_survives_restart() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine.spawn(sh("true")).unwrap();
    engine.pin_pane(id, true).unwrap();
    wait_for(
        &mut rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.id == id && info.state.is_exited()),
    );
    engine.restart(id, false).unwrap();
    assert!(engine.panes()[0].pinned);
    engine.shutdown();
}

/// The pane ids, in the user's order.
fn ordered(engine: &Engine) -> Vec<PaneId> {
    let mut panes = engine.panes();
    panes.sort_by_key(|p| (p.order, p.id));
    panes.into_iter().map(|p| p.id).collect()
}

fn three_panes(engine: &Engine) -> [PaneId; 3] {
    [(); 3].map(|()| engine.spawn(sh("sleep 5")).unwrap())
}

#[test]
fn move_pane_down_and_up() {
    let engine = Engine::new(EngineConfig::default());
    let [a, b, c] = three_panes(&engine);
    engine.move_pane(a, c).unwrap();
    assert_eq!(ordered(&engine), [b, c, a]);
    engine.move_pane(a, b).unwrap();
    assert_eq!(ordered(&engine), [a, b, c]);
    engine.move_pane(b, b).unwrap();
    assert_eq!(ordered(&engine), [a, b, c]);
    assert!(matches!(
        engine.move_pane(a, PaneId(999)),
        Err(CoreError::NoSuchPane(_))
    ));
    engine.shutdown();
}

#[test]
fn move_pane_rejects_other_workspace() {
    let engine = Engine::new(EngineConfig::default());
    let a = engine.spawn(sh("sleep 5")).unwrap();
    let other = engine.create_workspace(None, None);
    let b = engine
        .spawn(SpawnRequest {
            workspace: Some(other),
            ..sh("sleep 5")
        })
        .unwrap();
    assert!(matches!(
        engine.move_pane(a, b),
        Err(CoreError::OtherWorkspace)
    ));
    assert_eq!(ordered(&engine), [a, b]);
    engine.shutdown();
}

#[test]
fn move_pane_order_is_saved() {
    let engine = Engine::new(EngineConfig::default());
    let [a, b, c] = three_panes(&engine);
    for (id, name) in [(a, "a"), (b, "b"), (c, "c")] {
        engine.rename_pane(id, name.into()).unwrap();
    }
    engine.move_pane(c, a).unwrap();
    let names: Vec<String> = engine.saved().1.into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["c", "a", "b"]);
    engine.shutdown();
}

#[test]
fn move_pane_order_survives_restart() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let a = engine.spawn(sh("true")).unwrap();
    let b = engine.spawn(sh("sleep 5")).unwrap();
    engine.move_pane(b, a).unwrap();
    wait_for(
        &mut rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.id == a && info.state.is_exited()),
    );
    engine.restart(a, false).unwrap();
    assert_eq!(ordered(&engine), [b, a]);
    engine.shutdown();
}

#[test]
fn move_pane_keeps_new_panes_last() {
    let engine = Engine::new(EngineConfig::default());
    let [a, b, c] = three_panes(&engine);
    engine.move_pane(c, a).unwrap();
    let d = engine.spawn(sh("sleep 5")).unwrap();
    assert_eq!(ordered(&engine), [c, a, b, d]);
    engine.shutdown();
}
