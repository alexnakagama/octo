use super::*;

fn open_palette_with(a: &mut App, query: &str) {
    a.on_key(a.prefix.key());
    a.on_key(press(KeyCode::Char(':')));
    for c in query.chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
}

fn palette_selection(a: &App) -> Option<PaletteRow> {
    match a.mode {
        Mode::Palette { selected } => selected,
        mode => panic!("palette is closed: {mode:?}"),
    }
}

#[test]
fn palette_restarts_only_an_exited_agent() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    let row = PaletteRow::Command(Command::Restart);
    assert!(a.palette_pick(row).is_empty());
    assert_eq!(a.flash(), Some("only an exited agent can restart"));

    a.on_server(ServerMsg::PaneUpdated(info(
        1,
        AgentState::Exited { code: Some(1) },
    )));
    let restart = ClientMsg::Restart {
        pane: PaneId(1),
        fresh: false,
    };
    assert_eq!(a.palette_pick(row), vec![Action::Send(restart)]);
}

#[test]
fn palette_starts_on_the_most_urgent_other_agent() {
    let mut a = app(vec![
        info(1, AgentState::Waiting),
        info(2, AgentState::Idle),
        info(3, AgentState::Waiting),
    ]);
    open_palette_with(&mut a, "");
    let pane = |id| PaletteLine::Row(PaletteRow::Pane(PaneId(id)));
    // The focused one is last although it is waiting too.
    assert_eq!(
        a.palette_lines()[..4],
        [PaletteLine::Heading("Agents"), pane(3), pane(2), pane(1)]
    );
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.focused(), Some(PaneId(3)));
}

#[test]
fn palette_goes_to_a_pane_in_another_workspace() {
    let mut a = two_workspaces();
    open_palette_with(&mut a, "p4 two");
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.current, WorkspaceId(2));
    assert_eq!(a.focused(), Some(PaneId(4)));
    assert_eq!(a.input, "");
}

#[test]
fn palette_puts_the_best_group_first() {
    let mut pane = info(1, AgentState::Idle);
    pane.name = "azxoxoxm".into();
    let mut a = app(vec![pane]);
    open_palette_with(&mut a, "zoom");
    assert_eq!(
        palette_selection(&a),
        Some(PaletteRow::Command(Command::Zoom))
    );
    a.on_key(press(KeyCode::Enter));
    assert!(a.zoomed);
}

#[test]
fn palette_asks_before_closing_and_discarding() {
    let mut pane = info(1, AgentState::Idle);
    pane.branch = Some("octo/p1".into());
    for (query, pending) in [
        ("close agent", Pending::ClosePane(PaneId(1))),
        ("discard", Pending::Discard(PaneId(1))),
    ] {
        let mut a = app(vec![pane.clone()]);
        open_palette_with(&mut a, query);
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(a.mode, Mode::Confirm(pending));
    }
}

#[test]
fn palette_runs_nothing_when_the_selected_row_is_gone() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    open_palette_with(&mut a, "");
    assert_eq!(palette_selection(&a), Some(PaletteRow::Pane(PaneId(2))));
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    assert_eq!(palette_selection(&a), Some(PaletteRow::Pane(PaneId(1))));
}

#[test]
fn palette_keys_move_edit_and_close() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    open_palette_with(&mut a, "");
    let first = palette_selection(&a);
    a.on_key(press(KeyCode::Down));
    assert_ne!(palette_selection(&a), first);
    a.on_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
    assert_eq!(palette_selection(&a), first);
    a.on_key(press(KeyCode::Char('q')));
    a.on_key(press(KeyCode::Char('q')));
    assert_eq!(palette_selection(&a), None);
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    a.on_key(press(KeyCode::Backspace));
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.input, "");
}

#[test]
fn palette_paste_filters() {
    let mut a = two_workspaces();
    open_palette_with(&mut a, "");
    assert!(a.on_paste("p3\n".into()).is_empty());
    assert_eq!(palette_selection(&a), Some(PaletteRow::Pane(PaneId(3))));
}

#[test]
fn palette_mouse_picks_moves_and_closes() {
    let mouse = |kind, column, row| MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };
    let click = || mouse(MouseEventKind::Down(MouseButton::Left), 0, 0);
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    open_palette_with(&mut a, "");
    let first = palette_selection(&a);
    a.on_mouse(mouse(MouseEventKind::ScrollDown, 0, 0), None);
    assert_ne!(palette_selection(&a), first);
    a.on_mouse(mouse(MouseEventKind::ScrollUp, 0, 0), None);
    assert_eq!(palette_selection(&a), first);
    // A heading does nothing.
    a.on_mouse(click(), None);
    assert_eq!(palette_selection(&a), first);
    a.on_mouse(click(), Some(Target::PaletteOutside));
    assert_eq!(a.mode, Mode::Normal);
    open_palette_with(&mut a, "");
    a.on_mouse(
        click(),
        Some(Target::PaletteRow(PaletteRow::Pane(PaneId(2)))),
    );
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.focused(), Some(PaneId(2)));
}
