use super::*;

#[test]
fn overview_card_shows_the_pr_first() {
    let mut app = worktree_app(AgentState::Idle, 12);
    app.panes[0].info.pr = pull_request(7);
    app.mode = Mode::Overview { selected: 0 };
    let text = screen(&app, 100, 24);
    assert!(text.contains("#7 +12 −3"), "{text}");

    app.panes[0].info.changes = None;
    let text = screen(&app, 100, 24);
    assert!(text.contains(" #7 "), "{text}");
}

#[test]
fn overview_card_names_the_overlap() {
    let mut app = two_agent_app();
    app.panes[0].info.overlaps = vec![overlap(2, &["a.rs", "b.rs", "c.rs"])];
    app.mode = Mode::Overview { selected: 0 };
    let text = screen(&app, 100, 24);
    assert!(text.contains("⚠ shell: a.rs, b.rs +1"), "{text}");

    let mut third = app.panes[1].info.clone();
    third.id = PaneId(3);
    third.name = "codex".into();
    app.on_server(ServerMsg::PaneAdded(third));
    app.panes[0]
        .info
        .overlaps
        .push(overlap(3, &["a.rs", "b.rs", "c.rs", "d.rs"]));
    let text = screen(&app, 200, 24);
    assert!(text.contains("⚠ codex: a.rs, b.rs +2, +1 agent"), "{text}");

    // Peers the app doesn't know are left out.
    app.panes[0].info.overlaps = vec![overlap(9, &["a.rs"])];
    let text = screen(&app, 100, 24);
    assert!(!text.contains("⚠ "), "{text}");
}

#[test]
fn draws_the_overview() {
    let mut app = worktree_app(AgentState::Waiting, 1);
    app.on_server(ServerMsg::Output {
        pane: PaneId(1),
        seq: 1,
        data: b"all tests green".to_vec(),
    });
    let mut info = app.panes[0].info.clone();
    info.state_since = octo_protocol::now_ms() - 7_000;
    app.on_server(ServerMsg::PaneUpdated(info));
    command(&mut app, 'o');
    let text = render(&app);
    assert!(text.contains("waiting"));
    assert!(text.contains("all tests green"));
    assert!(text.contains("7s"));
    assert!(text.contains("octo/x"));
    assert!(text.contains("+1 −3"));
}

/// The buffer of the overview with `selected` picked.
fn overview(app: &mut App, selected: usize, width: u16, height: u16) -> Buffer {
    app.mode = Mode::Overview { selected };
    let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    term.backend().buffer().clone()
}

#[test]
fn reply_is_typed_in_the_card() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.panes[0].info.command = vec!["claude".into()];
    app.overview_cols = 1;
    command(&mut app, 'o');
    assert!(screen(&app, 80, 20).contains("r reply"));
    press(&mut app, KeyCode::Char('r'));
    press(&mut app, KeyCode::Char('g'));
    let text = screen(&app, 80, 20);
    let status = text.lines().last().unwrap();
    assert!(text.contains("› g▏"), "{text}");
    assert!(status.contains("enter send  esc cancel"), "{text}");
    assert!(!status.contains('▏'), "{text}");
    press(&mut app, KeyCode::Esc);

    set_activity(&mut app, octo_protocol::ActivityKind::Permission, "run rm");
    press(&mut app, KeyCode::Char('r'));
    let text = screen(&app, 80, 20);
    let keys = "1/2/3 choose  d deny  esc cancel";
    assert_eq!(text.matches(keys).count(), 2, "{text}");
}

#[test]
fn reply_in_the_list_opens_a_dialog() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.panes[0].info.command = vec!["claude".into()];
    command(&mut app, 'o');
    press(&mut app, KeyCode::Char('r'));
    press(&mut app, KeyCode::Char('g'));
    // Too short for a card.
    let text = screen(&app, 80, 7);
    assert!(text.contains("reply to claude"), "{text}");
    assert!(text.contains("g▏"), "{text}");
}

#[test]
fn overview_card_keeps_the_colors_of_the_output() {
    let mut app = worktree_app(AgentState::Working, 1);
    app.on_server(ServerMsg::Output {
        pane: PaneId(1),
        seq: 1,
        data: b"\x1b[32mgreen".to_vec(),
    });
    let buf = overview(&mut app, 0, 80, 10);
    // Inside the card, whose border starts at the corner of the screen.
    assert_eq!(buf[(1, 1)].symbol(), "g");
    assert_eq!(buf[(1, 1)].fg, Color::Indexed(2));
}

#[test]
fn overview_borders_mark_the_selected_and_waiting_cards() {
    let mut app = many(3);
    let mut info = app.panes[1].info.clone();
    info.state = AgentState::Waiting;
    app.on_server(ServerMsg::PaneUpdated(info));
    // The settled borders, once the state change stops glowing.
    for _ in 0..crate::app::PULSE_FRAMES {
        app.tick();
    }
    // Order: the waiting agent-2, then agent-1 and agent-3.
    let buf = overview(&mut app, 1, 80, 20);
    let theme = app.theme();
    let corner = |x: u16, y: u16| (buf[(x, y)].symbol().to_owned(), buf[(x, y)].fg);
    assert_eq!(corner(0, 0), ("┌".into(), theme.waiting));
    assert_eq!(corner(40, 0), ("┏".into(), theme.accent));
    assert_eq!(corner(0, 9), ("┌".into(), theme.border));
}

#[test]
fn overview_keys_follow_the_layout() {
    let mut app = many(3);
    command(&mut app, 'o');
    assert_eq!(overview_cols(&app, Rect::new(0, 0, 80, 20)), 2);
    assert!(screen(&app, 80, 20).contains("←↑↓→"));
    assert_eq!(overview_cols(&app, Rect::new(0, 0, 80, 7)), 0);
    assert!(!screen(&app, 80, 7).contains("←↑↓→"));
}

#[test]
fn overview_card_and_list_show_the_subagent_count() {
    let mut app = worktree_app(AgentState::Working, 1);
    set_subagents(&mut app, 2);
    set_activity(
        &mut app,
        octo_protocol::ActivityKind::Tool,
        "Edit src/main.rs",
    );
    command(&mut app, 'o');
    // Cards, then the list a small screen falls back to.
    for height in [30, 7] {
        let text = screen(&app, 110, height);
        assert!(text.contains("⑂2 Edit src/main.rs"), "{text}");
    }
}

#[test]
fn overview_card_shows_the_todo_progress() {
    let mut app = worktree_app(AgentState::Working, 1);
    set_todos(&mut app, 3, 5);
    set_activity(
        &mut app,
        octo_protocol::ActivityKind::Tool,
        "Edit src/main.rs",
    );
    command(&mut app, 'o');
    let text = screen(&app, 110, 30);
    let rows: Vec<&str> = text.lines().collect();
    let at = rows
        .iter()
        .position(|r| r.contains("▰▰▰▱▱ 3/5 · Writing tests"))
        .expect("progress line on the card");
    assert!(rows[at + 1].contains("Edit src/main.rs"), "{text}");
}

#[test]
fn cards_show_the_context_gauge() {
    let mut app = worktree_app(AgentState::Working, 1);
    app.panes[0].info.usage = Some(octo_protocol::TokenUsage {
        context: 124_000,
        window: Some(200_000),
        input: 100_000,
        output: 20_000,
        used_percent: None,
    });
    let buf = overview(&mut app, 0, 100, 10);
    let text: String = buf.content().iter().map(|c| c.symbol()).collect();
    assert!(text.contains("+1 −3 ━━━╌╌ 62% "), "{text}");

    app.panes[0].info.changes = None;
    let buf = overview(&mut app, 0, 100, 10);
    let text: String = buf.content().iter().map(|c| c.symbol()).collect();
    assert!(text.contains(" ━━━╌╌ 62% "), "{text}");
}

#[test]
fn card_gauge_drops_before_changes() {
    let mut app = worktree_app(AgentState::Working, 12);
    app.panes[0].info.usage = Some(octo_protocol::TokenUsage {
        context: 124_000,
        window: Some(200_000),
        input: 100_000,
        output: 20_000,
        used_percent: None,
    });
    let mut term = Terminal::new(TestBackend::new(13, 5)).unwrap();
    term.draw(|f| draw_card(f, &app, &app.panes[0], false, f.area()))
        .unwrap();
    let buf = term.backend().buffer();
    let text: String = buf.content().iter().map(|c| c.symbol()).collect();
    assert!(text.contains("+12 −3"), "{text}");
    assert!(!text.contains('%') && !text.contains('╌'), "{text}");
}

#[test]
fn overview_prefers_activity_over_last_line() {
    let mut app = worktree_app(AgentState::Waiting, 1);
    app.on_server(ServerMsg::Output {
        pane: PaneId(1),
        seq: 1,
        data: b"all tests green".to_vec(),
    });
    set_activity(
        &mut app,
        octo_protocol::ActivityKind::Permission,
        "Allow Bash: ls",
    );
    command(&mut app, 'o');
    // Too short for cards. The pane behind the list still shows the output;
    // the overview row must not.
    let text = screen(&app, 110, 7);
    let row = text
        .lines()
        .find(|r| r.contains('│') && r.contains("Allow Bash: ls"))
        .expect("overview row with the activity");
    assert!(!row.contains("all tests green"));
}

#[test]
fn card_border_pulses() {
    let mut app = many(2);
    let mut info = app.panes[1].info.clone();
    info.state = AgentState::Exited { code: Some(1) };
    app.on_server(ServerMsg::PaneUpdated(info));
    let error = app.theme().error;
    let corner = |buf: &Buffer| {
        buf.content()
            .iter()
            .any(|c| c.symbol() == "┏" && c.fg == error)
    };
    assert!(corner(&overview(&mut app, 0, 100, 10)));
    for _ in 0..crate::app::PULSE_FRAMES {
        app.tick();
    }
    assert!(!corner(&overview(&mut app, 0, 100, 10)));
}

#[test]
fn hit_in_overview_finds_cards() {
    let mut app = many(3);
    app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
    app.on_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
    assert!(matches!(app.mode, Mode::Overview { .. }));
    // Two cards over one, above the status line.
    let screen = Rect::new(0, 0, 80, 20);
    let at = |col, row| hit(&app, screen, col, row);
    assert_eq!(at(0, 0), Some(Target::OverviewRow(0)));
    assert_eq!(at(79, 8), Some(Target::OverviewRow(1)));
    assert_eq!(at(20, 12), Some(Target::OverviewRow(2)));
    assert_eq!(at(60, 12), Some(Target::OverviewOutside));
    assert_eq!(at(0, 19), Some(Target::OverviewOutside));
}

#[test]
fn overview_falls_back_to_the_list_on_a_small_screen() {
    let mut app = many(2);
    command(&mut app, 'o');
    let screen = Rect::new(0, 0, 120, 7);
    assert!(overview_grid(&app, screen).is_none());
    assert!(self::screen(&app, 120, 7).contains(" overview "));
    let area = overview_area(screen, 2);
    assert_eq!(
        hit(&app, screen, area.x + 2, area.y + 2),
        Some(Target::OverviewRow(1))
    );
    assert_eq!(hit(&app, screen, 0, 0), Some(Target::OverviewOutside));
    // The border belongs to the list but is no row.
    assert_eq!(hit(&app, screen, area.x, area.y), None);
}

#[test]
fn overview_says_when_there_are_no_agents() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.panes[0].info.command = vec!["/bin/zsh".into()];
    command(&mut app, 'o');
    let text = screen(&app, 80, 20);
    assert!(text.contains("no agents"), "{text}");
}
