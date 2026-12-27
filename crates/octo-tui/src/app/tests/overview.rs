use super::*;

#[test]
fn overview_moves_and_enter_focuses() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Waiting),
        info(3, AgentState::Idle),
    ]);
    assert_eq!(a.focused(), Some(PaneId(1)));
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('o')));
    // order: 2 (waiting), 1, 3; pane 1 is focused -> index 1
    assert_eq!(a.mode, Mode::Overview { selected: 1 });
    a.on_key(press(KeyCode::Char('j')));
    a.on_key(press(KeyCode::Char('j')));
    assert_eq!(a.mode, Mode::Overview { selected: 2 });
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.focused(), Some(PaneId(3)));
}

#[test]
fn overview_moves_through_the_grid() {
    let mut a = app((1..=5).map(|i| info(i, AgentState::Idle)).collect());
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('o')));
    // Two rows: 0 1 2 over 3 4.
    a.overview_cols = 3;
    let mut go = |code| {
        a.on_key(press(code));
        match a.mode {
            Mode::Overview { selected } => selected,
            _ => panic!("left the overview"),
        }
    };
    assert_eq!(go(KeyCode::Up), 0);
    assert_eq!(go(KeyCode::Left), 0);
    assert_eq!(go(KeyCode::Char('l')), 1);
    assert_eq!(go(KeyCode::Down), 4);
    assert_eq!(go(KeyCode::Down), 4);
    assert_eq!(go(KeyCode::Char('k')), 1);
    assert_eq!(go(KeyCode::Right), 2);
    // Nothing below in the shorter row: its last card.
    assert_eq!(go(KeyCode::Char('j')), 4);
    assert_eq!(go(KeyCode::Right), 4);
    assert_eq!(go(KeyCode::Char('h')), 3);
}

#[test]
fn overview_escape_keeps_focus_and_removal_clamps() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('o')));
    a.on_key(press(KeyCode::Down));
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
    assert_eq!(a.mode, Mode::Overview { selected: 0 });
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.focused(), Some(PaneId(1)));
}

#[test]
fn overview_selection_follows_its_pane() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('o')));
    a.on_key(press(KeyCode::Right));
    assert_eq!(a.mode, Mode::Overview { selected: 1 });
    // Waiting agents go first, so pane 2 moves to the front.
    a.on_server(ServerMsg::PaneUpdated(info(2, AgentState::Waiting)));
    assert_eq!(a.mode, Mode::Overview { selected: 0 });
    a.on_server(ServerMsg::PaneAdded(info(3, AgentState::Waiting)));
    let selected = a.overview_order().iter().position(|&id| id == PaneId(2));
    assert_eq!(
        a.mode,
        Mode::Overview {
            selected: selected.unwrap()
        }
    );
}

#[test]
fn mouse_overview_rows_and_outside() {
    let mut a = two();
    a.mode = Mode::Overview { selected: 0 };
    a.on_mouse(click(), Some(Target::OverviewRow(1)));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.focused(), Some(PaneId(2)));
    a.mode = Mode::Overview { selected: 0 };
    a.on_mouse(click(), Some(Target::OverviewOutside));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.focused(), Some(PaneId(2)));
}

#[test]
fn mouse_wheel_moves_overview_selection_and_diff() {
    let mut a = two();
    a.mode = Mode::Overview { selected: 0 };
    a.on_mouse(wheel(MouseEventKind::ScrollDown), None);
    assert_eq!(a.mode, Mode::Overview { selected: 1 });
    a.on_mouse(wheel(MouseEventKind::ScrollUp), None);
    assert_eq!(a.mode, Mode::Overview { selected: 0 });
    a.mode = Mode::Diff;
    a.diff = Some(DiffView::new(PaneId(1), vec!["x".into(); 50], false));
    a.on_mouse(wheel(MouseEventKind::ScrollDown), Some(Target::Diff));
    // The cursor is taken along when it would scroll out of view.
    assert_eq!(a.diff.as_ref().map(|d| (d.cursor, d.offset)), Some((3, 3)));
    a.on_mouse(wheel(MouseEventKind::ScrollUp), Some(Target::Diff));
    assert_eq!(a.diff.as_ref().map(|d| d.offset), Some(0));
}

fn shell(id: u32) -> PaneInfo {
    PaneInfo {
        command: vec!["/bin/zsh".into()],
        ..info(id, AgentState::Idle)
    }
}

#[test]
fn overview_leaves_plain_shells_out() {
    let mut by_hand = shell(3);
    by_hand.activity = Some(octo_protocol::Activity {
        kind: ActivityKind::Tool,
        text: "Edit a.rs".into(),
    });
    let mut a = app(vec![shell(1), info(2, AgentState::Idle), by_hand]);
    assert_eq!(a.overview_order(), [2, 3].map(PaneId));
    // The palette still finds the shell.
    let listed = a
        .palette_lines()
        .iter()
        .any(|l| matches!(l, PaletteLine::Row(PaletteRow::Pane(PaneId(1)))));
    assert!(listed);

    // The agent in pane 3 is gone: the selection stays on a card.
    a.mode = Mode::Overview { selected: 1 };
    a.on_server(ServerMsg::PaneUpdated(shell(3)));
    assert_eq!(a.mode, Mode::Overview { selected: 0 });
}
