use super::*;

#[test]
fn workspace_is_renamed_in_the_bar() {
    let mut app = worktree_app(AgentState::Idle, 1);
    // With one workspace there is no bar.
    command(&mut app, ',');
    press(&mut app, KeyCode::Char('x'));
    assert!(screen(&app, 80, 20).contains("rename workspace"));
    press(&mut app, KeyCode::Esc);

    let mut second = app.workspaces[0].clone();
    second.id = octo_protocol::WorkspaceId(2);
    second.order = 2;
    second.name = "other".into();
    app.workspaces.push(second);
    command(&mut app, ',');
    press(&mut app, KeyCode::Char('x'));
    let text = screen(&app, 80, 20);
    assert!(text.lines().next().unwrap().contains("1:x▏"), "{text}");
    assert!(!text.contains("rename workspace"), "{text}");
}

#[test]
fn header_drops_the_bar_before_the_counts_when_narrow() {
    let mut app = worktree_app(AgentState::Working, 12);
    app.panes[0].info.branch = None;
    let header = |cols| {
        let mut term = Terminal::new(TestBackend::new(cols, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        row_text(&term, 0)
    };
    let wide = header(44);
    assert!(wide.contains("working · +12 −3 ▰▰▰▰▰"), "{wide}");
    let narrow = header(32);
    assert!(narrow.contains("working · +12 −3"), "{narrow}");
    assert!(!narrow.contains('▰'), "{narrow}");
    let narrowest = header(24);
    assert!(!narrowest.contains('+'), "{narrowest}");
}

#[test]
fn bar_hidden_with_one_workspace() {
    let app = many(2);
    assert!(
        layout(
            Rect::new(0, 0, 120, 20),
            Some(SIDEBAR_WIDTH),
            app.show_bar()
        )
        .bar
        .is_none()
    );
    let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    assert!(!row_text(&term, 0).contains("main"));
    let app = with_bar();
    assert!(
        layout(
            Rect::new(0, 0, 120, 20),
            Some(SIDEBAR_WIDTH),
            app.show_bar()
        )
        .bar
        .is_some()
    );
}

#[test]
fn bar_shows_waiting_count() {
    let mut app = with_bar();
    let mut waiting = app.panes[0].info.clone();
    waiting.state = AgentState::Waiting;
    waiting.workspace = WorkspaceId(2);
    app.on_server(octo_protocol::ServerMsg::PaneUpdated(waiting));
    let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let row = row_text(&term, 0);
    assert!(row.contains("1:main"), "{row}");
    assert!(row.contains("2:two"), "{row}");
    assert!(row.contains("2:two ●1"), "{row}");
    assert!(!row.contains("1:main ●"), "{row}");
}
