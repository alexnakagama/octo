use super::*;

fn toast_app(texts: &[&str]) -> App {
    let mut app = worktree_app(AgentState::Idle, 1);
    for text in texts {
        app.toasts.push(Toast {
            text: (*text).into(),
            kind: ToastKind::Info,
            pane: None,
            born: Instant::now(),
        });
    }
    app
}

#[test]
fn toast_draws_top_right() {
    let app = toast_app(&["saved"]);
    let main = layout(Rect::new(0, 0, 100, 20), app.sidebar_cols(), app.show_bar()).main;
    assert_eq!(toast_areas(&app, main), [(0, Rect::new(91, main.y, 9, 3))]);
    let shown = screen(&app, 100, 20);
    let lines: Vec<&str> = shown.lines().collect();
    assert!(lines[0].ends_with("╭───────╮"), "{shown}");
    assert!(lines[1].ends_with("│› saved│"), "{shown}");
    assert!(lines[2].ends_with("╰───────╯"), "{shown}");
}

#[test]
fn toasts_stack_newest_first() {
    let app = toast_app(&["older", "newer"]);
    let shown = screen(&app, 100, 20);
    let lines: Vec<&str> = shown.lines().collect();
    assert!(lines[1].contains("› newer"), "{shown}");
    assert!(lines[4].contains("› older"), "{shown}");
    // No room for the second.
    assert_eq!(toast_areas(&app, Rect::new(0, 0, 100, 5)).len(), 1);
}

#[test]
fn long_toast_is_truncated() {
    let text = "修正".repeat(60);
    let app = toast_app(&[text.as_str()]);
    let main = Rect::new(30, 0, 70, 20);
    assert_eq!(toast_areas(&app, main), [(0, Rect::new(65, 0, 35, 3))]);
    let shown = screen(&app, 100, 20);
    assert!(shown.lines().nth(1).unwrap().contains('…'), "{shown}");
}

#[test]
fn long_warning_wraps_to_show_its_end() {
    let text = format!("{} the reason", "x".repeat(60));
    let mut app = toast_app(&["older", text.as_str()]);
    app.toasts.remove(0);
    app.toasts.push(Toast {
        text,
        kind: ToastKind::Warn,
        pane: None,
        born: Instant::now(),
    });
    let main = Rect::new(30, 0, 70, 20);
    let areas = toast_areas(&app, main);
    assert_eq!(areas[0], (0, Rect::new(65, 0, 35, 5)));
    // The next one starts under it.
    assert_eq!(areas[1].1.y, 5);
    let shown = screen(&app, 100, 20);
    assert!(shown.contains("reason"), "{shown}");
    // Cut with a mark when there are too few rows.
    let shown = screen(&app, 100, 4);
    assert!(shown.lines().nth(1).unwrap().contains('…'), "{shown}");
}

#[test]
fn toast_sits_below_the_bar() {
    let mut app = toast_app(&["saved"]);
    app.workspaces.push(octo_protocol::WorkspaceInfo {
        id: octo_protocol::WorkspaceId(2),
        name: "other".into(),
        cwd: None,
        order: 2,
    });
    assert!(app.show_bar());
    let shown = screen(&app, 100, 20);
    let lines: Vec<&str> = shown.lines().collect();
    assert!(!lines[0].contains('╭'), "{shown}");
    assert!(lines[2].ends_with("│› saved│"), "{shown}");
}
