use super::*;

/// Adds or replaces a pane that has just touched `path`.
fn touch(app: &mut App, id: u32, workspace: u32, path: &str) {
    let mut info = app.panes[0].info.clone();
    info.id = PaneId(id);
    info.workspace = WorkspaceId(workspace);
    info.name = format!("agent{id}");
    info.changed_files = Vec::new();
    info.touched = vec![octo_protocol::FileTouch {
        path: path.into(),
        at: octo_protocol::now_ms() - 7_000,
    }];
    app.on_server(ServerMsg::PaneAdded(info));
}

#[test]
fn draws_the_away_digest() {
    let mut app = worktree_app(AgentState::Idle, 1);
    let pane = app.panes[0].info.id;
    app.away = Some(octo_protocol::AwayDigest {
        since: 1_000,
        away_ms: 20 * 60_000,
        panes: vec![octo_protocol::AwayPane {
            id: pane,
            turns: 3,
            waiting: false,
            exited: false,
            files: vec!["a.rs".into()],
            files_total: 1,
            pr: None,
        }],
    });
    app.mode = Mode::Away { selected: 0 };
    let text = screen(&app, 100, 20);
    assert!(text.contains("While you were away · 20m"), "{text}");
    assert!(text.contains(&app.panes[0].info.name), "{text}");
    assert!(text.contains("3 turns · 1 file: a.rs"), "{text}");
    assert!(text.contains("Enter go · Esc close"), "{text}");
    app.away = None;
    assert!(screen(&app, 100, 20).contains("Nothing new"));
}

#[test]
fn draws_the_file_view() {
    let mut app = worktree_app(AgentState::Idle, 1);
    let mut info = app.panes[0].info.clone();
    info.changed_files = vec!["from_git.rs".into()];
    app.on_server(ServerMsg::PaneUpdated(info));
    touch(&mut app, 2, 1, &format!("{}/leaf.rs", "deep".repeat(40)));
    command(&mut app, 'F');
    let text = render(&app);
    assert!(text.contains("files"));
    assert!(text.contains("from_git.rs"));
    assert!(text.contains("changed"));
    // A long path keeps its end.
    assert!(text.contains("/leaf.rs"));
    assert!(text.contains("agent2"));
    assert!(text.contains("7s"));
    assert!(!text.contains('⚠'));
    let screen = Rect::new(0, 0, 110, 10);
    assert_eq!(hit(&app, screen, 0, 0), Some(Target::FilesOutside));
    assert_eq!(hit(&app, screen, 55, 4), None);
}

#[test]
fn file_view_marks_shared_files() {
    let mut app = worktree_app(AgentState::Idle, 1);
    touch(&mut app, 2, 1, "both.rs");
    touch(&mut app, 3, 1, "both.rs");
    command(&mut app, 'F');
    let text = render(&app);
    assert!(text.contains("⚠ both.rs"));
    assert!(text.contains("agent2"));
    assert!(text.contains("agent3"));
}

#[test]
fn file_view_heads_each_workspace_when_there_are_several() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.workspaces.push(octo_protocol::WorkspaceInfo {
        id: WorkspaceId(2),
        name: "elsewhere".into(),
        cwd: None,
        order: 2,
    });
    touch(&mut app, 2, 1, "one.rs");
    command(&mut app, 'F');
    assert!(!render(&app).contains(" main "));
    touch(&mut app, 3, 2, "two.rs");
    let text = render(&app);
    // The bar names the workspaces too, so look inside the view.
    let view = &text[text.find("╭ files").unwrap()..];
    let at = |s| view.find(s).unwrap();
    assert!(at(" main ") < at("one.rs"));
    assert!(at("one.rs") < at("elsewhere "));
    assert!(at("elsewhere ") < at("two.rs"));
}

#[test]
fn file_view_empty_state() {
    let mut app = worktree_app(AgentState::Idle, 1);
    command(&mut app, 'F');
    assert!(render(&app).contains("No files changed yet"));
}
