use super::*;

#[test]
fn offline_keys_only_detach() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.go_offline("link down".into());
    for code in [KeyCode::Char('d'), KeyCode::Char('x'), KeyCode::Enter] {
        assert!(a.on_key(press(code)).is_empty());
    }
    // Another key between the prefix and `d` cancels the prefix.
    assert!(a.on_key(prefix()).is_empty());
    assert!(a.on_key(press(KeyCode::Char('x'))).is_empty());
    assert!(a.on_key(press(KeyCode::Char('d'))).is_empty());
    assert!(a.on_key(prefix()).is_empty());
    a.go_offline("still down".into());
    assert_eq!(a.on_key(press(KeyCode::Char('d'))), vec![Action::Detach]);
    assert_eq!(a.offline.as_deref(), Some("still down"));
}

#[test]
fn offline_detaches_from_any_mode_and_drops_input() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.mode = Mode::Prompt(PromptFor::RenamePane(PaneId(1)));
    a.input = "half".into();
    a.go_offline("link down".into());
    assert!(a.on_paste("text".into()).is_empty());
    let click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    assert!(a.on_mouse(click, None).is_empty());
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    assert_eq!(a.input, "half");
    assert_eq!(a.mode, Mode::Prompt(PromptFor::RenamePane(PaneId(1))));
    a.on_key(prefix());
    assert_eq!(a.on_key(press(KeyCode::Char('d'))), vec![Action::Detach]);
}

#[test]
fn offline_keeps_a_prefix_already_pressed() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.on_key(prefix());
    a.go_offline("link down".into());
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.on_key(press(KeyCode::Char('d'))), vec![Action::Detach]);
}

#[test]
fn resync_follows_the_daemon_and_keeps_local_state() {
    let mut a = two_workspaces();
    a.show_split(PaneId(2), PaneId(1), Dir::Right);
    a.drafts.insert(PaneId(1), Vec::new());
    a.viewed.insert(PaneId(1), HashMap::new());
    let size = Size { rows: 20, cols: 80 };
    let sizes = vec![PaneSize {
        pane: PaneId(1),
        size,
    }];
    a.set_sizes(size, sizes.clone());
    a.pending_focus = Some(PaneId(9));
    a.go_offline("link down".into());

    let panes = vec![
        info(1, AgentState::Working),
        info(2, AgentState::Idle),
        in_ws(5, 3, AgentState::Idle),
    ];
    a.resync(welcome(panes, vec![ws(1, "main"), ws(3, "three")]));

    assert_eq!(a.offline, None);
    assert_eq!(a.server_version, "new");
    let ids: Vec<u32> = a.panes.iter().map(|p| p.info.id.0).collect();
    assert_eq!(ids, [1, 2, 5]);
    assert_eq!(a.panes[0].info.state, AgentState::Working);
    let spaces: Vec<u32> = a.workspaces.iter().map(|w| w.id.0).collect();
    assert_eq!(spaces, [1, 3]);
    assert_eq!(a.focused(), Some(PaneId(2)));
    let splits = a.splits.as_ref().unwrap();
    assert!(splits.contains(PaneId(1)) && splits.contains(PaneId(2)));
    assert!(a.drafts.contains_key(&PaneId(1)));
    assert!(a.viewed.contains_key(&PaneId(1)));
    assert_eq!(a.pending_focus, None);
    // The sizes are asked for again, as the daemon may have lost them.
    assert!(a.set_sizes(size, sizes).is_some());
}

#[test]
fn resync_leaves_a_workspace_that_is_gone() {
    let mut a = two_workspaces();
    a.switch_workspace(WorkspaceId(2));
    a.go_offline("link down".into());
    a.resync(welcome(
        vec![info(1, AgentState::Idle)],
        vec![ws(1, "main")],
    ));
    assert_eq!(a.current, WorkspaceId(1));
    assert_eq!(a.focused(), Some(PaneId(1)));
}

#[test]
fn notice_is_flashed() {
    let mut a = app(vec![]);
    a.on_server(ServerMsg::Notice {
        message: "kept branch octo/x".into(),
    });
    assert_eq!(a.flash(), Some("kept branch octo/x"));
}

#[test]
fn update_available_keeps_only_a_newer_release() {
    let mut a = app(vec![]);
    for latest in [env!("CARGO_PKG_VERSION"), "0.0.1"] {
        a.on_server(ServerMsg::UpdateAvailable {
            latest: latest.into(),
        });
        assert_eq!(a.latest_version, None);
    }
    a.on_server(ServerMsg::UpdateAvailable {
        latest: "999.0.0".into(),
    });
    assert_eq!(a.latest_version.as_deref(), Some("999.0.0"));
}

#[test]
fn removal_moves_focus_and_resync_replaces_panes() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert_eq!(a.focused(), Some(PaneId(2)));
    a.on_server(ServerMsg::Panes(vec![info(3, AgentState::Idle)]));
    let ids: Vec<u32> = a.panes.iter().map(|p| p.info.id.0).collect();
    assert_eq!(ids, vec![3]);
    assert_eq!(a.focused(), Some(PaneId(3)));
}

fn waiting_notification(id: u32) -> Action {
    Action::Notify {
        title: "octo".into(),
        body: format!("p{id} is waiting"),
    }
}

fn pulse(a: &App, id: u32) -> Option<PulseKind> {
    let entry = a.panes.iter().find(|p| p.info.id == PaneId(id)).unwrap();
    entry.pulse_amount(a.frame).map(|(kind, _)| kind)
}

#[test]
fn waiting_pulses() {
    let mut a = app(vec![info(1, AgentState::Working)]);
    update(&mut a, 1, AgentState::Waiting);
    assert_eq!(pulse(&a, 1), Some(PulseKind::Waiting));
}

#[test]
fn idle_from_working_pulses_ok() {
    let mut a = app(vec![info(1, AgentState::Working)]);
    update(&mut a, 1, AgentState::Idle);
    assert_eq!(pulse(&a, 1), Some(PulseKind::Done));

    let mut a = app(vec![info(1, AgentState::Waiting)]);
    update(&mut a, 1, AgentState::Idle);
    assert_eq!(pulse(&a, 1), None);
}

#[test]
fn exit_code_1_pulses_error() {
    let mut a = app(vec![info(1, AgentState::Working)]);
    update(&mut a, 1, AgentState::Exited { code: Some(1) });
    assert_eq!(pulse(&a, 1), Some(PulseKind::Failed));
}

#[test]
fn upsert_doesnt_pulse() {
    let mut a = app(vec![info(1, AgentState::Working)]);
    a.on_server(ServerMsg::PaneAdded(info(2, AgentState::Waiting)));
    a.on_server(ServerMsg::Panes(vec![
        info(1, AgentState::Waiting),
        info(2, AgentState::Waiting),
    ]));
    assert!(a.panes.iter().all(|p| p.pulse.is_none()));
}

#[test]
fn animations_off_doesnt_pulse() {
    let mut a = app(vec![info(1, AgentState::Working)]);
    a.animations = false;
    update(&mut a, 1, AgentState::Waiting);
    assert_eq!(pulse(&a, 1), None);
}

#[test]
fn the_pulse_expires_after_12_ticks() {
    let mut a = app(vec![info(1, AgentState::Working)]);
    update(&mut a, 1, AgentState::Waiting);
    for _ in 1..PULSE_FRAMES {
        a.tick();
        assert_eq!(pulse(&a, 1), Some(PulseKind::Waiting));
    }
    a.tick();
    assert_eq!(pulse(&a, 1), None);
}

#[test]
fn unfocused_pane_turning_waiting_notifies() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Working),
    ]);
    assert_eq!(
        update(&mut a, 2, AgentState::Waiting),
        vec![waiting_notification(2)]
    );
    assert_eq!(a.toasts.iter().next().unwrap().text, "p2 is waiting");
}

#[test]
fn waiting_toast_names_the_pane() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Working),
    ]);
    update(&mut a, 2, AgentState::Waiting);
    let t = a.toasts.iter().next().unwrap();
    assert_eq!(t.kind, ToastKind::Waiting);
    assert_eq!(t.pane, Some(PaneId(2)));
    assert_eq!(t.text, "p2 is waiting");
}

#[test]
fn exit_of_unfocused_pane_toasts() {
    for (code, kind, text) in [
        (Some(0), ToastKind::Done, "p2 finished"),
        (None, ToastKind::Done, "p2 finished"),
        (Some(3), ToastKind::Failed, "p2 failed (exit 3)"),
    ] {
        let mut a = app(vec![
            info(1, AgentState::Idle),
            info(2, AgentState::Working),
        ]);
        assert!(update(&mut a, 2, AgentState::Exited { code }).is_empty());
        let t = a.toasts.iter().next().unwrap();
        assert_eq!(
            (t.kind, t.pane, t.text.as_str()),
            (kind, Some(PaneId(2)), text)
        );
        // Only the change into the state is announced.
        a.toasts = Toasts::default();
        update(&mut a, 2, AgentState::Exited { code });
        assert!(a.toasts.iter().next().is_none());
    }
    let mut a = app(vec![info(1, AgentState::Working)]);
    update(&mut a, 1, AgentState::Exited { code: Some(0) });
    assert!(a.toasts.iter().next().is_none());
}

#[test]
fn new_pr_trouble_asks_for_attention_once() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Waiting),
    ]);
    a.on_server(ServerMsg::PaneUpdated(failing_pr(2, AgentState::Waiting)));
    assert_eq!(
        a.take_actions(),
        vec![Action::Notify {
            title: "octo".into(),
            body: "p2: CI failed on PR #7".into(),
        }]
    );
    a.on_server(ServerMsg::PaneUpdated(failing_pr(2, AgentState::Waiting)));
    assert!(a.take_actions().is_empty());
}

#[test]
fn focused_pane_does_not_notify() {
    let mut a = app(vec![info(1, AgentState::Working)]);
    assert!(update(&mut a, 1, AgentState::Waiting).is_empty());
    assert!(a.flash().is_none());
}

#[test]
fn waiting_to_waiting_does_not_notify() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Waiting),
    ]);
    assert!(update(&mut a, 2, AgentState::Waiting).is_empty());
}

#[test]
fn attach_with_waiting_panes_does_not_notify() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Waiting),
    ]);
    assert!(a.take_actions().is_empty());
    a.on_server(ServerMsg::Panes(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Waiting),
        info(3, AgentState::Waiting),
    ]));
    a.on_server(ServerMsg::PaneAdded(info(4, AgentState::Waiting)));
    assert!(a.take_actions().is_empty());
}
