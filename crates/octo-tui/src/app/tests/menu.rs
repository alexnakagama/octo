use super::*;

#[test]
fn prefix_r_renames_focused_pane() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('r')));
    assert_eq!(a.mode, Mode::Prompt(PromptFor::RenamePane(PaneId(1))));
    assert_eq!(a.input, "p1");
    for _ in 0..2 {
        a.on_key(press(KeyCode::Backspace));
    }
    for c in " api ".chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        vec![Action::Send(ClientMsg::RenamePane {
            pane: PaneId(1),
            name: "api".into()
        })]
    );
    assert_eq!(a.mode, Mode::Normal);

    // No focused pane: `r` does nothing.
    let mut empty = app(Vec::new());
    empty.mode = Mode::Normal;
    empty.on_key(prefix());
    empty.on_key(press(KeyCode::Char('r')));
    assert_eq!(empty.mode, Mode::Normal);
}

#[test]
fn rename_pane_empty_sends_nothing() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    // Unchanged name.
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('r')));
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    // Empty name.
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('r')));
    for _ in 0..2 {
        a.on_key(press(KeyCode::Backspace));
    }
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn pin_key_and_menu_send_the_opposite_of_the_pin() {
    let on = MenuFor::Pane {
        pane: PaneId(1),
        col: 0,
        row: 0,
    };
    let mut a = two();
    assert_eq!(a.menu_items(on), ["Rename", "Pin", "Close"]);
    for pinned in [true, false] {
        let sent = [Action::Send(ClientMsg::PinPane {
            pane: PaneId(1),
            pinned,
        })];
        a.on_key(prefix());
        assert_eq!(a.on_key(press(KeyCode::Char('*'))), sent);
        a.open_menu(on);
        assert_eq!(a.on_key(press(KeyCode::Char('p'))), sent);
        assert_eq!(a.mode, Mode::Normal);
        a.open_menu(on);
        assert_eq!(a.on_mouse(click(), Some(Target::MenuItem(1))), sent);
        a.panes[0].info.pinned = true;
    }
    assert_eq!(a.menu_items(on), ["Rename", "Unpin", "Close"]);
}

#[test]
fn workspace_menu_has_no_pin() {
    let mut a = two_workspaces();
    let on = MenuFor::Workspace(WorkspaceId(2));
    assert_eq!(a.menu_items(on), ["Rename", "Close"]);
    a.open_menu(on);
    assert!(a.on_key(press(KeyCode::Char('p'))).is_empty());
    assert!(matches!(a.mode, Mode::Menu { .. }));
}

#[test]
fn agent_menu_closes_when_its_agent_goes() {
    let right = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Right),
        ..click()
    };
    let mut a = two();
    a.on_mouse(right, Some(Target::Sidebar(PaneId(1))));
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
    assert!(matches!(a.mode, Mode::Menu { .. }));
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn workspace_menu_selection_follows_the_pointer() {
    let moved = MouseEvent {
        kind: MouseEventKind::Moved,
        ..click()
    };
    let at = |selected| Mode::Menu {
        on: MenuFor::Workspace(WorkspaceId(1)),
        selected,
    };
    let mut a = two_workspaces();
    click_workspace(&mut a, 1);
    a.on_mouse(moved, Some(Target::MenuItem(1)));
    assert_eq!(a.mode, at(1));
    // Leaving the menu keeps the last selection.
    a.on_mouse(moved, Some(Target::MenuOutside));
    assert_eq!(a.mode, at(1));
    a.on_mouse(moved, Some(Target::MenuItem(0)));
    assert_eq!(a.mode, at(0));
}

#[test]
fn workspace_menu_rename_starts_from_the_name() {
    let mut a = two_workspaces();
    click_workspace(&mut a, 1);
    a.on_mouse(click(), Some(Target::MenuItem(0)));
    assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(1))));
    assert_eq!(a.input, "main");
    a.on_key(press(KeyCode::Char('2')));
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        vec![Action::Send(ClientMsg::RenameWorkspace {
            workspace: WorkspaceId(1),
            name: "main2".into()
        })]
    );
}

#[test]
fn workspace_menu_close_asks_first() {
    let mut a = two_workspaces();
    click_workspace(&mut a, 1);
    a.on_mouse(click(), Some(Target::MenuItem(1)));
    assert_eq!(
        a.mode,
        Mode::Confirm(Pending::CloseWorkspace(WorkspaceId(1)))
    );
    assert_eq!(
        a.on_key(press(KeyCode::Char('y'))),
        vec![Action::Send(ClientMsg::CloseWorkspace {
            workspace: WorkspaceId(1)
        })]
    );
}

#[test]
fn workspace_menu_keys() {
    let mut a = two_workspaces();
    click_workspace(&mut a, 1);
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Down));
    assert_eq!(
        a.mode,
        Mode::Menu {
            on: MenuFor::Workspace(WorkspaceId(1)),
            selected: 1
        }
    );
    a.on_key(press(KeyCode::Enter));
    assert_eq!(
        a.mode,
        Mode::Confirm(Pending::CloseWorkspace(WorkspaceId(1)))
    );
    a.on_key(press(KeyCode::Esc));
    click_workspace(&mut a, 1);
    a.on_key(press(KeyCode::Char('r')));
    assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(1))));
    a.on_key(press(KeyCode::Esc));
    click_workspace(&mut a, 1);
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn workspace_menu_closes_when_its_workspace_goes() {
    let mut a = two_workspaces();
    click_workspace(&mut a, 1);
    a.on_server(ServerMsg::WorkspaceRemoved {
        workspace: WorkspaceId(2),
    });
    // Down to one workspace: no bar, so no menu.
    assert_eq!(a.mode, Mode::Normal);
}
