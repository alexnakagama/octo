use super::*;

fn open_board(a: &mut App) {
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('B')));
}

#[test]
fn board_cards_settle_like_sidebar_groups() {
    let mut a = app(vec![agent(1, AgentState::Working)]);
    let update = |a: &mut App, state, state_since| {
        a.on_server(ServerMsg::PaneUpdated(PaneInfo {
            state_since,
            ..worktree(agent(1, state))
        }));
    };
    let now = octo_protocol::now_ms();
    update(&mut a, AgentState::Idle, now);
    assert_eq!(a.board_columns()[0], [PaneId(1)], "still held");
    a.panes[0].info.state_since = now - GROUP_HOLD_MS;
    a.tick();
    assert_eq!(a.board_columns()[2], [PaneId(1)]);
    update(&mut a, AgentState::Waiting, now);
    assert_eq!(a.board_columns()[1], [PaneId(1)], "needs the user");
}

#[test]
fn board_lists_oldest_first_and_counts_the_quiet() {
    let since = |id, state, state_since| PaneInfo {
        state_since,
        ..info(id, state)
    };
    let shell = PaneInfo {
        command: vec!["sh".into()],
        ..info(7, AgentState::Idle)
    };
    let a = app(vec![
        since(1, AgentState::Working, 20),
        since(2, AgentState::Working, 10),
        since(3, AgentState::Working, 20),
        since(4, AgentState::Idle, 0),
        since(5, AgentState::Exited { code: Some(0) }, 0),
        since(6, AgentState::Exited { code: Some(1) }, 0),
        shell,
    ]);
    assert_eq!(a.board_columns()[0], [PaneId(2), PaneId(1), PaneId(3)]);
    assert_eq!(a.board_quiet(), (1, 2), "the shell is not counted");
}

#[test]
fn board_keys_move_between_cards_and_open_one() {
    let mut a = app(vec![
        agent(1, AgentState::Working),
        agent(2, AgentState::Working),
        agent(3, AgentState::Working),
        worktree(agent(4, AgentState::Idle)),
    ]);
    open_board(&mut a);
    assert_eq!(selected(&a), Some(PaneId(1)));
    let mut go = |code| {
        a.on_key(press(code));
        selected(&a).map(|id| id.0)
    };
    assert_eq!(go(KeyCode::Char('j')), Some(2));
    assert_eq!(go(KeyCode::Down), Some(3));
    assert_eq!(go(KeyCode::Down), Some(3));
    // Needs you is empty and skipped; the row is clamped.
    assert_eq!(go(KeyCode::Char('l')), Some(4));
    assert_eq!(go(KeyCode::Right), Some(4));
    assert_eq!(go(KeyCode::Left), Some(1));
    assert_eq!(go(KeyCode::Up), Some(1));
    assert_eq!(go(KeyCode::Char('l')), Some(4));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.focused(), Some(PaneId(4)));
}

#[test]
fn board_closes_and_survives_having_no_cards() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    for code in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('B')] {
        open_board(&mut a);
        for other in [KeyCode::Char('j'), KeyCode::Char('l'), KeyCode::Enter] {
            a.on_key(press(other));
            assert_eq!(selected(&a), None);
        }
        a.on_key(press(code));
        assert_eq!(a.mode, Mode::Normal);
    }
}

#[test]
fn board_mouse_scrolls_and_opens_cards() {
    let mut a = app(vec![
        agent(1, AgentState::Working),
        agent(2, AgentState::Working),
    ]);
    open_board(&mut a);
    let mouse = |kind| MouseEvent {
        kind,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    a.on_mouse(mouse(MouseEventKind::ScrollDown), None);
    assert_eq!(selected(&a), Some(PaneId(2)));
    a.on_mouse(mouse(MouseEventKind::ScrollUp), None);
    assert_eq!(selected(&a), Some(PaneId(1)));
    let click = mouse(MouseEventKind::Down(MouseButton::Left));
    a.on_mouse(click, Some(Target::BoardOutside));
    assert_eq!(selected(&a), Some(PaneId(1)));
    a.on_mouse(click, Some(Target::BoardCard(PaneId(2))));
    assert_eq!((a.mode, a.focused()), (Mode::Normal, Some(PaneId(2))));
}

#[test]
fn board_stage_keys_act_on_the_selected_agent() {
    let with_pr = PaneInfo {
        pr: Some(PullRequest {
            number: 7,
            url: String::new(),
            branch: "p".into(),
        }),
        ..worktree(agent(2, AgentState::Working))
    };
    let mut a = app(vec![agent(1, AgentState::Working), with_pr]);
    let pane = PaneId(2);
    let mut on = |id: u32, key| {
        a.mode = Mode::Board {
            selected: Some(PaneId(id)),
        };
        let actions = a.on_key(press(KeyCode::Char(key)));
        (actions, a.mode, a.focused())
    };
    for key in ['v', 'm', 'P', 'f'] {
        let (actions, mode, _) = on(1, key);
        assert!(actions.is_empty());
        assert!(matches!(mode, Mode::Board { .. }), "{key}");
    }
    let (actions, mode, focused) = on(2, 'v');
    assert_eq!(actions, [Action::Send(ClientMsg::Diff { pane })]);
    assert_eq!((mode, focused), (Mode::Normal, Some(pane)));
    assert_eq!(on(2, 'm').1, Mode::Confirm(Pending::Merge(pane)));
    assert!(!on(2, 'P').0.is_empty(), "opens the pull request");
    assert_eq!(on(2, 'f').1, Mode::Normal);
}
