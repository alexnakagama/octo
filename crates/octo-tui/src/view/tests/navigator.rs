use super::*;

#[test]
fn draws_the_navigator_grouped_by_workspace() {
    let mut app = two_agent_app();
    app.on_server(ServerMsg::WorkspaceAdded(octo_protocol::WorkspaceInfo {
        id: WorkspaceId(2),
        name: "website".into(),
        cwd: None,
        order: 2,
    }));
    let mut third = app.panes[0].info.clone();
    third.id = PaneId(3);
    third.workspace = WorkspaceId(2);
    third.name = "codex".into();
    app.on_server(ServerMsg::PaneAdded(third));
    command(&mut app, 'g');
    let mut term = Terminal::new(TestBackend::new(110, 12)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let rows: Vec<String> = (0..12).map(|y| row_text(&term, y)).collect();
    let top = rows.iter().position(|r| r.contains(" go to ")).unwrap();
    for (i, want) in ["1:main (current)", "claude", "shell", "2:website", "codex"]
        .iter()
        .enumerate()
    {
        let row = &rows[top + 1 + i];
        assert!(row.contains(want), "{want} not in {row}");
    }
}

#[test]
fn hit_in_navigator_follows_the_scroll() {
    let mut app = many(9);
    command(&mut app, 'g');
    // Ten rows (a workspace and nine panes), six of them visible.
    let screen = Rect::new(0, 0, 120, 8);
    let pane = |id| Some(Target::NavigatorRow(NavRow::Pane(PaneId(id))));
    assert_eq!(
        hit(&app, screen, 60, 1),
        Some(Target::NavigatorRow(NavRow::Workspace(WorkspaceId(1))))
    );
    assert_eq!(hit(&app, screen, 60, 6), pane(5));
    for _ in 0..8 {
        app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    }
    assert_eq!(hit(&app, screen, 60, 1), pane(4));
    assert_eq!(hit(&app, screen, 60, 6), pane(9));
    assert_eq!(hit(&app, screen, 0, 0), Some(Target::NavigatorOutside));
}
