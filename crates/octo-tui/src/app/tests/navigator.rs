use super::*;

fn open_navigator(a: &mut App) {
    a.on_key(a.prefix.key());
    a.on_key(press(KeyCode::Char('g')));
}

#[test]
fn navigator_lists_panes_under_their_workspace() {
    let mut a = two_workspaces();
    a.on_server(ServerMsg::WorkspaceAdded(ws(3, "empty")));
    let w = |id| NavRow::Workspace(WorkspaceId(id));
    let p = |id| NavRow::Pane(PaneId(id));
    assert_eq!(
        a.navigator_rows(),
        vec![w(1), p(1), p(2), w(2), p(3), p(4), w(3)]
    );
    open_navigator(&mut a);
    assert_eq!(a.mode, Mode::Navigator { selected: p(1) });
}

#[test]
fn navigator_goes_to_a_pane_in_another_workspace() {
    let mut a = two_workspaces();
    open_navigator(&mut a);
    for _ in 0..4 {
        a.on_key(press(KeyCode::Down));
    }
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.current, WorkspaceId(2));
    assert_eq!(a.focused(), Some(PaneId(4)));
}

#[test]
fn navigator_goes_to_a_workspace_and_keeps_its_focus() {
    let mut a = two_workspaces();
    a.show(PaneId(4));
    a.show(PaneId(1));
    open_navigator(&mut a);
    a.on_key(press(KeyCode::Char('j')));
    a.on_key(press(KeyCode::Char('j')));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.current, WorkspaceId(2));
    assert_eq!(a.focused(), Some(PaneId(4)));
}

#[test]
fn navigator_closes_without_moving() {
    for code in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('g')] {
        let mut a = two_workspaces();
        open_navigator(&mut a);
        a.on_key(press(KeyCode::Down));
        a.on_key(press(code));
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.focused(), Some(PaneId(1)));
    }
}

#[test]
fn navigator_selection_survives_changes() {
    let mut a = two_workspaces();
    a.show(PaneId(3));
    open_navigator(&mut a);
    let selected = |row| Mode::Navigator { selected: row };
    // Rows above the selection come and go: same row.
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    a.on_server(ServerMsg::PaneAdded(info(5, AgentState::Idle)));
    assert_eq!(a.mode, selected(NavRow::Pane(PaneId(3))));
    // The row itself goes: its workspace, then the current one.
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(3) });
    assert_eq!(a.mode, selected(NavRow::Workspace(WorkspaceId(2))));
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(4) });
    a.on_server(ServerMsg::WorkspaceRemoved {
        workspace: WorkspaceId(2),
    });
    assert_eq!(a.mode, selected(NavRow::Workspace(WorkspaceId(1))));
}
