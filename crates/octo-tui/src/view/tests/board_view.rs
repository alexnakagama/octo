use super::*;

/// Agent 1 working, agent 2 with changes to review, agent 3 idle, with
/// the board open.
fn board_app() -> App {
    let mut app = many(3);
    for (i, state) in [AgentState::Working, AgentState::Idle, AgentState::Idle]
        .into_iter()
        .enumerate()
    {
        app.panes[i].info.command = vec!["claude".into()];
        app.panes[i].info.name = format!("agent-{}", i + 1);
        app.panes[i].info.state = state;
    }
    app.panes[1].info.branch = Some("octo/fix".into());
    app.panes[1].info.changes = Some(DiffStat {
        files: 1,
        insertions: 12,
        deletions: 3,
    });
    app.panes[0].column = Some(Column::Working);
    app.panes[1].column = Some(Column::Review);
    app.panes[2].column = None;
    app.mode = Mode::Board { selected: None };
    app
}

#[test]
fn board_draws_columns_cards_and_footer() {
    let shown = screen(&board_app(), 130, 20);
    let lines: Vec<&str> = shown.lines().collect();
    for heading in [
        "Working 1",
        "Needs you 0",
        "Ready to review 1",
        "PR open 0",
        "Merged 0",
    ] {
        assert!(lines[0].contains(heading), "{shown}");
    }
    assert!(lines[1].contains("agent-1"), "{shown}");
    assert!(lines[1].contains("agent-2"), "{shown}");
    assert!(lines[3].contains("octo/fix +12 −3"), "{shown}");
    assert!(lines[18].contains("1 idle"), "{shown}");
    assert!(!shown.contains("agent-3"), "{shown}");
}

#[test]
fn board_says_how_many_cards_are_cut() {
    let mut app = many(4);
    for p in &mut app.panes {
        p.column = Some(Column::Merged);
    }
    app.mode = Mode::Board { selected: None };
    let shown = screen(&app, 120, 12);
    assert!(shown.contains("Merged 4"), "{shown}");
    assert!(shown.contains("+2 more"), "{shown}");
}

#[test]
fn board_is_a_list_on_a_narrow_screen() {
    let shown = screen(&board_app(), 80, 20);
    let lines: Vec<&str> = shown.lines().collect();
    assert!(lines[0].contains("Working 1"), "{shown}");
    assert!(lines[1].contains("agent-1"), "{shown}");
    assert!(lines[2].contains("Ready to review 1"), "{shown}");
    assert!(lines[3].contains("agent-2"), "{shown}");
    assert!(lines[18].contains("1 idle"), "{shown}");
    assert!(!shown.contains("Needs you"), "{shown}");
}

#[test]
fn board_list_keeps_the_selection_visible() {
    let mut app = many(9);
    for p in &mut app.panes {
        p.column = Some(Column::Merged);
    }
    app.mode = Mode::Board {
        selected: Some(PaneId(9)),
    };
    let shown = screen(&app, 80, 7);
    assert!(shown.contains("agent-9"), "{shown}");
    assert!(!shown.contains("agent-1"), "{shown}");
}

#[test]
fn board_says_when_it_has_no_cards() {
    let mut app = many(1);
    app.panes[0].info.command = vec!["claude".into()];
    app.panes[0].column = None;
    app.mode = Mode::Board { selected: None };
    for width in [80, 130] {
        let shown = screen(&app, width, 20);
        assert!(shown.contains("No agents on the board"), "{shown}");
        assert!(shown.contains("1 idle"), "{shown}");
    }
}

#[test]
fn board_clicks_hit_the_cards_drawn() {
    let app = board_app();
    let card = |id| Some(Target::BoardCard(PaneId(id)));
    let wide = Rect::new(0, 0, 130, 20);
    assert_eq!(hit(&app, wide, 3, 2), card(1));
    assert_eq!(hit(&app, wide, 55, 4), card(2));
    assert_eq!(hit(&app, wide, 30, 2), Some(Target::BoardOutside));
    assert_eq!(hit(&app, wide, 3, 19), None, "the status line");
    let narrow = Rect::new(0, 0, 80, 20);
    assert_eq!(hit(&app, narrow, 3, 1), card(1));
    assert_eq!(hit(&app, narrow, 3, 3), card(2));
    assert_eq!(hit(&app, narrow, 3, 0), Some(Target::BoardOutside));
}
