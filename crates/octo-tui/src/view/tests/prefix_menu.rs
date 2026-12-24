use super::*;

#[test]
fn prefix_hints_include_split_keys() {
    let mut app = two_agent_app();
    app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
    let text = render(&app);
    assert!(text.contains("split right"));
    assert!(text.contains("unsplit"));
}

#[test]
fn prefix_hints_include_review_keys() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
    let text = render(&app);
    for hint in ["Review", "v diff", "m merge", "u update", "X discard"] {
        assert!(text.contains(hint), "missing {hint}");
    }
}

#[test]
fn prefix_menu_wraps_on_a_narrow_terminal() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
    let mut term = Terminal::new(TestBackend::new(60, 30)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let text: String = (0..30).map(|y| row_text(&term, y)).collect();
    for hint in [
        "Agents",
        "Review",
        "Splits",
        "Workspaces",
        "t theme",
        "q quit",
    ] {
        assert!(text.contains(hint), "missing {hint}");
    }
}
