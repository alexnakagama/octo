use super::*;

#[test]
fn exit_card_keys_restart_only_while_the_card_shows() {
    let mut a = app(vec![info(1, AgentState::Exited { code: Some(0) })]);
    let restart = |fresh| {
        vec![Action::Send(ClientMsg::Restart {
            pane: PaneId(1),
            fresh,
        })]
    };
    assert!(a.on_key(press(KeyCode::Char('r'))).is_empty(), "not drawn");

    let draw_at = |a: &mut App, rows, cols| {
        let size = Size { rows, cols };
        let pane = PaneId(1);
        a.set_sizes(size, vec![PaneSize { pane, size }]);
    };
    draw_at(&mut a, 20, 80);
    assert_eq!(a.on_key(press(KeyCode::Char('r'))), restart(false));
    assert_eq!(a.on_key(press(KeyCode::Char('R'))), restart(true));
    let shifted = KeyEvent::new(KeyCode::Char('R'), KeyModifiers::SHIFT);
    assert_eq!(a.on_key(shifted), restart(true));
    assert!(a.on_key(ctrl('r')).is_empty());
    assert!(a.on_key(press(KeyCode::Char('x'))).is_empty());

    draw_at(&mut a, 4, 80);
    assert!(a.on_key(press(KeyCode::Char('r'))).is_empty(), "no card");
    assert!(a.flash().is_some_and(|f| f.contains("has exited")));
}

#[test]
fn typing_goes_to_focused_pane() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    assert_eq!(a.focused(), Some(PaneId(1)));
    let actions = a.on_key(press(KeyCode::Char('x')));
    assert_eq!(
        actions,
        vec![Action::Send(ClientMsg::Input {
            pane: PaneId(1),
            data: b"x".to_vec()
        })]
    );
}

#[test]
fn prefix_commands() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.on_key(prefix());
    assert_eq!(a.mode, Mode::Prefix);
    a.on_key(press(KeyCode::Char('n')));
    assert_eq!(a.focused(), Some(PaneId(2)));
    assert_eq!(a.mode, Mode::Normal);

    a.on_key(prefix());
    assert_eq!(
        a.on_key(press(KeyCode::Char('x'))),
        vec![Action::Send(ClientMsg::Close { pane: PaneId(2) })]
    );
    a.on_key(prefix());
    assert_eq!(a.on_key(press(KeyCode::Char('d'))), vec![Action::Detach]);
}

#[test]
fn workspace_prefix_commands() {
    let mut a = two_workspaces();
    let key = |a: &mut App, c: char| {
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char(c)))
    };
    key(&mut a, '2');
    assert_eq!(a.current, WorkspaceId(2));
    key(&mut a, ')');
    assert_eq!(a.current, WorkspaceId(1));
    key(&mut a, '(');
    assert_eq!(a.current, WorkspaceId(2));
    key(&mut a, '9');
    assert_eq!(a.current, WorkspaceId(2));

    // Close asks first.
    assert!(key(&mut a, '&').is_empty());
    assert_eq!(
        a.mode,
        Mode::Confirm(Pending::CloseWorkspace(WorkspaceId(2)))
    );
    assert_eq!(
        a.on_key(press(KeyCode::Char('y'))),
        vec![Action::Send(ClientMsg::CloseWorkspace {
            workspace: WorkspaceId(2)
        })]
    );

    // Rename: Enter sends, an empty name keeps the old one.
    key(&mut a, ',');
    for c in " dev ".chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        vec![Action::Send(ClientMsg::RenameWorkspace {
            workspace: WorkspaceId(2),
            name: "dev".into()
        })]
    );
    key(&mut a, ',');
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    key(&mut a, ',');
    a.on_key(press(KeyCode::Char('x')));
    assert!(a.on_key(press(KeyCode::Esc)).is_empty());
    assert_eq!(a.mode, Mode::Normal);

    // New: ask the server, then prompt for a name once it exists.
    assert_eq!(
        key(&mut a, 'C'),
        vec![Action::Send(ClientMsg::CreateWorkspace {
            name: None,
            cwd: None
        })]
    );
    a.on_server(ServerMsg::WorkspaceCreated {
        workspace: WorkspaceId(3),
    });
    assert_eq!(a.mode, Mode::Normal);
    a.on_server(ServerMsg::WorkspaceAdded(ws(3, "3")));
    assert_eq!(a.current, WorkspaceId(3));
    assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(3))));
}

#[test]
fn ctrl_up_and_down_switch_agents_without_the_prefix() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Idle),
        info(3, AgentState::Idle),
    ]);
    let go = |a: &mut App, code| {
        let actions = a.on_key(KeyEvent::new(code, KeyModifiers::CONTROL));
        let typed = actions
            .iter()
            .any(|x| matches!(x, Action::Send(ClientMsg::Input { .. })));
        assert!(!typed, "the agent must not get the key");
        a.focused
    };
    let first = a.focused;
    let second = go(&mut a, KeyCode::Down);
    assert_ne!(second, first);
    assert_eq!(go(&mut a, KeyCode::Up), first);
    // Up from the first agent wraps to the last.
    let last = go(&mut a, KeyCode::Up);
    assert_ne!(last, first);
    assert_ne!(last, second);
    assert_eq!(go(&mut a, KeyCode::Down), first);
}

#[test]
fn prefix_q_asks_then_shuts_the_server_down() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.on_key(prefix());
    assert!(a.on_key(press(KeyCode::Char('q'))).is_empty());
    assert_eq!(a.mode, Mode::Confirm(Pending::Quit));
    assert_eq!(
        a.on_key(press(KeyCode::Char('y'))),
        vec![Action::Send(ClientMsg::Shutdown)]
    );
    assert_eq!(a.mode, Mode::Normal);

    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('q')));
    assert!(a.on_key(press(KeyCode::Char('n'))).is_empty());
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn default_prefix_is_ctrl_b() {
    let p = Prefix::default();
    assert_eq!(Prefix::parse("C-b"), Ok(p));
    assert!(p.matches(&ctrl('b')));
    assert!(!p.matches(&press(KeyCode::Char('b'))));
    assert!(!p.matches(&ctrl('a')));
    assert_eq!(p.to_string(), "Ctrl-B");
}

#[test]
fn parses_ctrl_space() {
    let p = Prefix::parse("C-Space").unwrap();
    assert!(p.matches(&ctrl(' ')));
    assert!(p.matches(&ctrl('@')));
    assert!(!p.matches(&press(KeyCode::Char(' '))));
    assert!(!p.matches(&ctrl('b')));
    assert_eq!(p.to_string(), "Ctrl-Space");
}

#[test]
fn parses_prefix_chars() {
    let p = Prefix::parse("C-a").unwrap();
    assert_eq!(Prefix::parse("C-A"), Ok(p));
    assert!(p.matches(&ctrl('a')));
    assert!(!p.matches(&press(KeyCode::Char('a'))));
    assert!(!p.matches(&ctrl(' ')));
    assert_eq!(p.to_string(), "Ctrl-A");
    // Legacy terminals report Ctrl-\ as Ctrl-4.
    assert!(Prefix::parse("C-\\").unwrap().matches(&ctrl('4')));
}

#[test]
fn rejects_bad_prefixes() {
    for s in [
        "", "a", "C-", "C-ab", "M-a", "C-space", "C-é", "C-[", "C-m", "C-M", "C-i",
    ] {
        assert!(Prefix::parse(s).is_err(), "{s:?}");
    }
}

#[test]
fn custom_prefix_replaces_ctrl_space() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.prefix = Prefix::parse("C-a").unwrap();
    let send = |data: u8| {
        vec![Action::Send(ClientMsg::Input {
            pane: PaneId(1),
            data: vec![data],
        })]
    };
    assert_eq!(a.on_key(ctrl(' ')), send(0));
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.on_key(ctrl('a')).is_empty());
    assert_eq!(a.mode, Mode::Prefix);
    assert_eq!(a.on_key(ctrl('a')), send(1), "a double prefix sends it");
    assert_eq!(a.mode, Mode::Normal);

    a.on_server(ServerMsg::PaneUpdated(info(
        1,
        AgentState::Exited { code: Some(0) },
    )));
    a.on_key(press(KeyCode::Char('x')));
    assert_eq!(a.flash(), Some("this agent has exited: Ctrl-A x closes it"));
}

#[test]
fn exited_panes_swallow_input() {
    let mut a = app(vec![info(1, AgentState::Exited { code: Some(0) })]);
    assert!(a.on_key(press(KeyCode::Char('x'))).is_empty());
    assert!(a.flash().is_some());
}
