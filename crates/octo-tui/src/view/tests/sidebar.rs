use super::*;

fn sidebar_rows_of(app: &App, height: u16) -> Vec<String> {
    let mut term = Terminal::new(TestBackend::new(110, height)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    (0..height).map(|y| sidebar_line(&term, y)).collect()
}

fn summary_of(rows: &[String]) -> Option<&String> {
    rows.iter()
        .find(|r| r.contains(" idle") || r.contains(" working"))
}

#[test]
fn sidebar_summary_counts_the_states() {
    let mut app = many(2);
    app.panes[0].info.state = AgentState::Working;
    app.panes[1].info.state = AgentState::Waiting;
    let rows = sidebar_rows_of(&app, 40);
    // On the last row of the sidebar (the status bar is below), under a blank one.
    assert!(rows[38].contains("● 1 waiting"), "{rows:?}");
    assert!(rows[38].contains("● 1 working"), "{rows:?}");
    assert!(rows[37].trim().is_empty(), "{rows:?}");
}

#[test]
fn sidebar_summary_shows_with_room_and_hides_without() {
    assert!(summary_of(&sidebar_rows_of(&many(2), 40)).is_some());
    assert!(summary_of(&sidebar_rows_of(&many(2), 6)).is_none());
    assert!(summary_of(&sidebar_rows_of(&many(0), 40)).is_none());
    // The rail has no room for it.
    let mut term = Terminal::new(TestBackend::new(50, 40)).unwrap();
    let app = many(2);
    term.draw(|f| draw(f, &app)).unwrap();
    assert!(!(0..40).any(|y| row_text(&term, y).contains("● 2 idle")));
}

#[test]
fn sidebar_summary_colors_the_waiting_dot() {
    let mut app = many(2);
    app.panes[1].info.state = AgentState::Waiting;
    let mut term = Terminal::new(TestBackend::new(110, 40)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let buf = term.backend().buffer();
    let waiting = app.theme().waiting;
    let found = (0..29).any(|x| buf[(x, 38)].symbol() == "●" && buf[(x, 38)].fg == waiting);
    assert!(found);
}

#[test]
fn summary_area_needs_the_free_rows() {
    let inner = Rect::new(2, 3, 29, 20);
    let row = |bottom: u16| (SidebarRow::Pane(PaneId(1)), Rect::new(2, 3, 29, bottom - 3));
    // The bottom row, as wide as the sidebar.
    let area = summary_area(&[], inner).unwrap();
    assert_eq!(
        area,
        Rect::new(2, 23 - summary::HEIGHT, 29, summary::HEIGHT)
    );
    // Exactly the height plus a blank row is enough; one less is not.
    let fits = 23 - summary::HEIGHT - 1;
    assert!(summary_area(&[row(fits)], inner).is_some());
    assert!(summary_area(&[row(fits + 1)], inner).is_none());
}

#[test]
fn layout_slims_sidebar_when_narrow() {
    let at = |width, wide: bool| {
        let sidebar = wide.then_some(SIDEBAR_WIDTH);
        layout(Rect::new(0, 0, width, 40), sidebar, false)
    };
    let wide = at(120, true);
    assert!(wide.sidebar.is_some() && wide.rail.is_none());
    assert_eq!(wide.term_size(), Size { rows: 38, cols: 90 });
    for areas in [at(120, false), at(50, true), at(50, false)] {
        assert!(areas.sidebar.is_none());
        assert_eq!(areas.rail.map(|r| r.width), Some(RAIL_WIDTH));
        assert_eq!(areas.main.x, RAIL_WIDTH);
    }
    for wide in [true, false] {
        let none = at(44, wide);
        assert!(none.sidebar.is_none() && none.rail.is_none());
        assert_eq!(none.main.width, 44);
    }
}

#[test]
fn layout_uses_the_sidebar_width() {
    let at = |width, sidebar| layout(Rect::new(0, 0, width, 40), Some(sidebar), false);
    assert_eq!(at(120, 45).sidebar.map(|r| r.width), Some(45));
    assert_eq!(at(120, 45).main.width, 75);
    // A small terminal keeps room for the panes.
    assert_eq!(at(90, 80).sidebar.map(|r| r.width), Some(50));
    for sidebar in [SIDEBAR_MIN, SIDEBAR_MAX] {
        let narrow = at(69, sidebar);
        assert!(narrow.sidebar.is_none() && narrow.rail.is_some());
    }
}

#[test]
fn draws_sidebar_and_status() {
    let app = App::new(
        Welcome {
            server_version: env!("CARGO_PKG_VERSION").into(),
            workspaces: vec![octo_protocol::WorkspaceInfo {
                id: octo_protocol::WorkspaceId(1),
                name: "main".into(),
                cwd: None,
                order: 1,
            }],
            panes: vec![PaneInfo {
                id: PaneId(1),
                workspace: octo_protocol::WorkspaceId(1),
                name: "claude".into(),
                profile: "claude".into(),
                command: vec!["claude".into()],
                cwd: None,
                state: AgentState::Waiting,
                title: None,
                branch: None,
                changes: None,
                base: None,
                overlaps: Vec::new(),
                pr: None,
                pr_status: None,
                restored: false,
                state_since: 0,
                spawned_at: 0,
                activity: None,
                todos: None,
                subagents: Vec::new(),
                queued: Vec::new(),
                usage: None,
                touched: Vec::new(),
                changed_files: Vec::new(),
                issue: None,
                order: 0,
                pinned: false,
            }],
            profiles: vec!["claude".into()],
            away: None,
        },
        None,
        Prefix::default(),
        true,
    );
    let mut term = Terminal::new(TestBackend::new(100, 10)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let text: String = term
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect();
    assert!(text.contains("claude"));
    assert!(text.contains("waiting"));
    assert!(text.contains("1 waiting"));
}

#[test]
fn ratio_blocks_splits_by_share() {
    assert_eq!(ratio_blocks(stat(5, 0)), 5);
    assert_eq!(ratio_blocks(stat(0, 5)), 0);
    assert_eq!(ratio_blocks(stat(1, 1000)), 1);
    assert_eq!(ratio_blocks(stat(1000, 1)), 4);
    assert_eq!(ratio_blocks(stat(3, 2)), 3);
    assert_eq!(ratio_blocks(stat(u32::MAX, u32::MAX)), 3);
}

#[test]
fn change_spans_falls_back_as_room_shrinks() {
    let theme = Theme::default();
    let text = |c, room| -> String {
        change_spans(c, room, &theme)
            .iter()
            .map(|s| s.content.as_ref())
            .collect()
    };
    let c = Some(stat(12, 3));
    assert_eq!(text(c, 13), " +12 −3 ▰▰▰▰▰");
    assert_eq!(text(c, 12), " +12 −3");
    assert_eq!(text(c, 7), " +12 −3");
    assert_eq!(text(c, 6), "");
    assert_eq!(text(None, 80), "");
    assert_eq!(text(Some(stat(0, 0)), 80), "");
}

/// An agent with everything a row can show, in a sidebar of `width`.
fn crowded_app(order: SidebarOrder, width: u16) -> App {
    let mut app = worktree_app(AgentState::Waiting, 1234);
    app.sidebar_order = order;
    app.sidebar_width = width;
    app.panes[0].info.name = "a-rather-long-agent-name".into();
    app.panes[0].info.base = base(12, &[]);
    app.panes[0].info.pr = pull_request(1234);
    app.panes[0].info.overlaps = vec![overlap(2, &["a", "b"])];
    set_todos(&mut app, 3, 5);
    set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit a.rs");
    app.panes[0].info.usage = Some(octo_protocol::TokenUsage {
        context: 124_000,
        window: Some(200_000),
        input: 100_000,
        output: 20_000,
        used_percent: None,
    });
    app
}

/// The sidebar's rows, without its edge.
fn sidebar_text(app: &App) -> Vec<String> {
    let inner = usize::from(app.sidebar_width - 1);
    screen(app, 140, 12)
        .lines()
        .map(|row| {
            row.chars()
                .take(inner)
                .collect::<String>()
                .trim_end()
                .into()
        })
        .collect()
}

#[test]
fn sidebar_rows_fit_the_narrowest_width() {
    let rows = sidebar_text(&crowded_app(SidebarOrder::Created, SIDEBAR_MIN));
    assert_eq!(rows[1], "▌1 ● ✻ a-rather-lo…");
    assert_eq!(rows[2], "▌    ▰▱▱ 3/5 E… 62%");

    let rows = sidebar_text(&crowded_app(SidebarOrder::Attention, SIDEBAR_MIN));
    assert_eq!(rows[2], "▌● ✻ a-rather-long…");
    assert_eq!(rows[3], "▌  ▰▱▱ 3/5 Edi… 62%");
    assert_eq!(rows[4], "");
}

#[test]
fn sidebar_rows_use_the_widest_width() {
    let badges = "↓12 ⚠2 #1234 +1234 −3";
    let gauge = "━━━╌╌ 62%";
    let rows = sidebar_text(&crowded_app(SidebarOrder::Created, SIDEBAR_MAX));
    let first = format!("▌1 ● ✻ a-rather-long-agent-name {badges}");
    assert_eq!(rows[1], first);
    assert!(rows[2].ends_with(gauge), "{rows:?}");
    assert_eq!(width(&rows[2]), usize::from(SIDEBAR_MAX - 1));

    let rows = sidebar_text(&crowded_app(SidebarOrder::Attention, SIDEBAR_MAX));
    assert_eq!(rows[2], format!("▌● ✻ a-rather-long-agent-name {badges}"));
    assert!(rows[3].ends_with(gauge), "{rows:?}");
    assert_eq!(rows[4], "");
}

#[test]
fn sidebar_shows_change_stats_only_when_they_fit() {
    assert!(render(&worktree_app(AgentState::Idle, 12)).contains("+12 −3"));
    let mut app = worktree_app(AgentState::Waiting, 4_000_000_000);
    app.panes[0].info.title = None;
    app.panes[0].info.name = "claude-with-a-long-name".into();
    // The sidebar's columns only: the tile header has room for the stats.
    let huge: String = screen(&app, 110, 10)
        .lines()
        .map(|row| {
            row.chars()
                .take(usize::from(SIDEBAR_WIDTH))
                .collect::<String>()
        })
        .collect();
    assert!(!huge.contains("+4000000000"), "{huge}");
    assert!(huge.contains("claude"), "{huge}");
}

#[test]
fn sidebar_shows_how_the_base_stands() {
    let mut app = worktree_app(AgentState::Idle, 12);
    app.panes[0].info.base = base(0, &[]);
    assert!(!render(&app).contains('↓'));
    app.panes[0].info.base = base(2, &[]);
    assert!(render(&app).contains("↓2 +12 −3"));
    app.panes[0].info.base = base(2, &["a"]);
    assert!(render(&app).contains("conflict +12 −3"));

    // The stats win over the badge.
    app.panes[0].info.name = "agent-name".into();
    let text = render(&app);
    assert!(!text.contains("conflict"), "{text}");
    assert!(text.contains("+12 −3"), "{text}");
}

#[test]
fn sidebar_shows_how_many_files_are_shared() {
    let mut app = worktree_app(AgentState::Idle, 12);
    assert!(!render(&app).contains('⚠'));
    app.panes[0].info.base = base(2, &[]);
    app.panes[0].info.overlaps = vec![overlap(2, &["a", "b"]), overlap(3, &["b", "c"])];
    assert!(render(&app).contains("↓2 ⚠3 +12 −3"));

    // The stats and the base win over the count.
    app.panes[0].info.name = "agent-name-".into();
    let text = render(&app);
    assert!(!text.contains('⚠'), "{text}");
    assert!(text.contains("↓2 +12 −3"), "{text}");
}

#[test]
fn sidebar_shows_the_pr_if_there_is_room() {
    let mut app = worktree_app(AgentState::Idle, 12);
    app.panes[0].info.base = base(2, &[]);
    app.panes[0].info.pr = pull_request(7);
    assert!(render(&app).contains("↓2 #7 +12 −3"));

    app.panes[0].info.name = "agent-name-long".into();
    let text = render(&app);
    assert!(!text.contains("#7"), "{text}");
    assert!(text.contains("+12 −3"), "{text}");
}

#[test]
fn agent_is_renamed_in_the_sidebar() {
    let mut app = worktree_app(AgentState::Idle, 1);
    command(&mut app, 'r');
    let text = screen(&app, 80, 20);
    let status = text.lines().last().unwrap();
    assert!(text.contains("1 ○ ✻ claude▏"), "{text}");
    assert!(status.contains("enter save  esc cancel"), "{text}");
    assert!(!text.contains("rename agent"), "{text}");
    // Too narrow for a sidebar.
    let text = screen(&app, 40, 20);
    assert!(text.contains("rename agent"), "{text}");
    assert!(text.contains("claude▏"), "{text}");
}

#[test]
fn default_theme_colors() {
    let app = worktree_app(AgentState::Waiting, 1);
    let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let style = |x: u16, y: u16| {
        let cell = &term.backend().buffer()[(x, y)];
        (cell.fg, cell.bg)
    };
    let header_bg = Color::Indexed(240);
    assert_eq!(style(31, 0), (Color::Magenta, header_bg)); // glyph
    let claude = Color::from_u32(0xD97757);
    assert_eq!(style(33, 0), (claude, header_bg)); // icon
    assert_eq!(style(35, 0), (Color::Reset, header_bg)); // name
    let row_bg = Color::Indexed(236);
    assert_eq!(style(1, 1), (Color::DarkGray, row_bg)); // number
    assert_eq!(style(3, 1), (Color::Magenta, row_bg)); // glyph
    assert_eq!(style(5, 1), (claude, row_bg)); // icon
    assert_eq!(style(7, 1), (Color::Reset, row_bg)); // name
    let status_bg = Color::Indexed(234);
    let badge_bg = Color::Indexed(240);
    assert_eq!(style(1, 9), (Color::Reset, badge_bg)); // mode badge
    assert_eq!(style(50, 9), (Color::Reset, status_bg));
    assert_eq!(style(98, 9), (Color::Cyan, status_bg)); // prefix key
}

#[test]
fn sidebar_shows_the_profile_icon() {
    let app = worktree_app(AgentState::Idle, 1);
    let term = drawn(&app);
    assert!(sidebar_line(&term, 1).contains("○ ✻ claude"));
    let cell = term.backend().buffer().content().iter();
    let icon = cell.filter(|c| c.symbol() == "✻").map(|c| c.fg).next();
    assert_eq!(icon, Some(Color::from_u32(0xD97757)));
}

#[test]
fn icons_off_leaves_the_layout_alone() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.icons.style = crate::icons::IconStyle::Off;
    let term = drawn(&app);
    assert!(sidebar_line(&term, 1).contains("○ claude"));
    assert!(!render(&app).contains('✻'));
}

#[test]
fn sidebar_says_no_state_words() {
    for state in [
        AgentState::Idle,
        AgentState::Working,
        AgentState::Waiting,
        AgentState::Exited { code: Some(1) },
    ] {
        let app = worktree_app(state, 1);
        let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        for y in 1..3 {
            let row: String = row_text(&term, y).chars().take(30).collect();
            assert!(!row.contains(state.label()), "{row}");
        }
        // The ball carries the color.
        let (_, color) = state_glyph(state, app.frame, &app.theme());
        assert_eq!(term.backend().buffer()[(3, 1)].fg, color);
    }
}

#[test]
fn sidebar_colors_stats_and_bars_every_focused_line() {
    let mut app = worktree_app(AgentState::Idle, 12);
    app.panes[0].info.title = Some("fixing".into());
    let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    for y in [1, 2] {
        let cell = &term.backend().buffer()[(0, y)];
        assert_eq!((cell.symbol(), cell.fg), ("▌", app.theme().accent));
    }
    let fg = |symbol: &str| {
        let buf = term.backend().buffer();
        let x = (0..30).find(|&x| buf[(x, 1)].symbol() == symbol);
        buf[(x.expect(symbol), 1)].fg
    };
    assert_eq!(fg("+"), app.theme().ok);
    assert_eq!(fg("−"), app.theme().error);
}

#[test]
fn sidebar_title_counts_agents() {
    assert!(render(&many(2)).contains("2 agents"));
    let mut app = many(2);
    app.sidebar_order = SidebarOrder::Attention;
    let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    assert!(row_text(&term, 0).contains(" octo "));
    assert!(!row_text(&term, 0).contains("attention"));
    assert!(!row_text(&term, 0).contains("agents"));
    let heading: String = row_text(&term, 1).chars().take(29).collect();
    assert_eq!(heading, format!(" QUIET {} 2 ", "─".repeat(19)));
}

#[test]
fn sidebar_heading_has_a_rule_when_it_fits() {
    let app = many(1);
    let theme = app.theme();
    let heading = |total| sidebar_heading(&theme, SidebarGroup::NeedsYou, 3, total);

    let line = heading(usize::from(SIDEBAR_MIN) - 1);
    assert_eq!(line.to_string(), " NEEDS YOU ───── 3 ");
    assert_eq!(line.spans[0].style.fg, Some(theme.waiting));
    assert_eq!(line.spans[1].style.fg, Some(theme.border));
    assert_eq!(line.spans[2].style.fg, Some(theme.waiting));
    assert!(!line.spans[1].style.add_modifier.contains(Modifier::BOLD));

    assert_eq!(heading(15).to_string(), " NEEDS YOU ─ 3 ");
    assert_eq!(heading(14).to_string(), " NEEDS YOU  3 ");
}

/// The sidebar's columns of row `y`.
fn sidebar_line(term: &Terminal<TestBackend>, y: u16) -> String {
    row_text(term, y).chars().take(29).collect()
}

#[test]
fn grouped_entries_have_two_lines_in_any_state() {
    let mut app = many(4);
    let waiting = &mut app.panes[1].info;
    waiting.state = AgentState::Waiting;
    waiting.branch = Some("fix".into());
    waiting.base = base(3, &[]);
    waiting.activity = Some(octo_protocol::Activity {
        kind: octo_protocol::ActivityKind::Permission,
        text: "Run cargo publish".into(),
    });
    app.panes[2].info.state = AgentState::Working;
    app.sidebar_order = SidebarOrder::Attention;
    app.tick();
    let term = drawn(&app);
    let line = |y| sidebar_line(&term, y).trim_end().to_owned();
    assert!(line(1).starts_with(" NEEDS YOU"));
    assert_eq!(line(2), " ! $ agent-2 ↓3");
    assert_eq!(line(3), "   Run cargo publish");
    assert_eq!(line(4), "");
    assert!(line(5).starts_with(" WORKING"));
    assert_eq!(line(8), "");
    assert!(line(9).starts_with(" QUIET"));
    assert_eq!(line(10), "▌○ $ agent-1");
    assert_eq!(line(11), "▌");
    assert_eq!(line(12), " ○ $ agent-4");
    assert_eq!(line(13), "");
    let buf = term.backend().buffer();
    let theme = app.theme();
    assert_eq!(buf[(1, 1)].fg, theme.waiting);
    assert_eq!(buf[(3, 3)].fg, theme.muted);
    assert_eq!(buf[(5, 12)].fg, theme.muted);
    assert_ne!(buf[(5, 10)].fg, theme.muted);
}

#[test]
fn grouped_entry_keeps_every_focus_bar() {
    let mut app = worktree_app(AgentState::Waiting, 12);
    app.panes[0].info.name = "修正する".repeat(10);
    app.sidebar_order = SidebarOrder::Attention;
    app.tick();
    let term = drawn(&app);
    let buf = term.backend().buffer();
    for y in 2..=3 {
        assert_eq!(buf[(0, y)].symbol(), "▌");
    }
}

#[test]
fn grouped_entry_puts_badges_by_the_name() {
    let mut app = worktree_app(AgentState::Working, 12);
    app.panes[0].info.base = base(2, &[]);
    app.panes[0].info.pr = pull_request(7);
    app.sidebar_order = SidebarOrder::Attention;
    app.tick();
    assert!(sidebar_line(&drawn(&app), 2).contains("claude ↓2 #7 +12 −3"));

    app.panes[0].info.name = "agent-name-long".into();
    let line = sidebar_line(&drawn(&app), 2);
    assert!(!line.contains("#7"), "{line}");
    assert!(line.contains("+12 −3"), "{line}");
}

#[test]
fn typing_to_a_finished_agent_keeps_its_stats() {
    let mut app = worktree_app(AgentState::Waiting, 12);
    app.panes[0].info.usage = usage(62);
    set_todos(&mut app, 3, 5);
    app.sidebar_order = SidebarOrder::Attention;
    app.tick();
    let entry = |app: &App| {
        let term = drawn(app);
        [2, 3].map(|y| sidebar_line(&term, y))
    };
    let waiting = entry(&app);
    assert!(waiting[1].contains("3/5"), "{waiting:?}");
    assert!(waiting[1].contains("62%"), "{waiting:?}");
    assert!(waiting[0].contains("+12 −3"), "{waiting:?}");

    // The first key makes it idle, and it moves to QUIET.
    app.panes[0].info.state = AgentState::Idle;
    app.tick();
    assert_eq!(app.panes[0].group, SidebarGroup::Quiet);
    let quiet = entry(&app);
    assert_eq!(quiet[1], waiting[1]);
    assert!(quiet[0].contains("+12 −3"), "{quiet:?}");
}

#[test]
fn quiet_agent_shows_its_context_on_its_only_line() {
    let mut app = many(2);
    app.panes[1].info.usage = usage(91);
    app.panes[1].info.changes = Some(DiffStat {
        files: 1,
        insertions: 12,
        deletions: 3,
    });
    app.sidebar_order = SidebarOrder::Attention;
    app.tick();
    let line = |app: &App, total| {
        let lines = grouped_entry(app, &app.panes[1], total, 1, false);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].width(), total);
        lines[0].to_string()
    };
    assert_eq!(line(&app, 29), " ○ $ agent-2 +12 −3       91%");
    let entry = grouped_entry(&app, &app.panes[1], 29, 1, false);
    let last = entry[0].spans.last().unwrap();
    assert_eq!(last.style.fg, Some(app.theme().warn));
    // It outlasts the badges, and a long name makes room for it.
    assert_eq!(line(&app, 19), " ○ $ agent-2    91%");
    app.panes[1].info.name = "a-very-long-agent-name".into();
    let long = line(&app, 19);
    assert!(long.ends_with("… 91%"), "{long}");
    // The gauge on the second line already says it.
    let two = grouped_entry(&app, &app.panes[1], 29, 2, false);
    assert!(!two[0].to_string().contains("91%"));
    assert!(two[1].to_string().contains("91%"));
}

#[test]
fn grouped_sidebar_renames_in_place() {
    let mut app = many(1);
    app.sidebar_order = SidebarOrder::Attention;
    app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
    app.on_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
    assert_eq!(sidebar_line(&drawn(&app), 2).trim_end(), "▌○ $ agent-1▏");
}

#[test]
fn sidebar_line_two_shows_activity_over_title() {
    let mut app = worktree_app(AgentState::Working, 1);
    let line = |app: &App| {
        let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        row_text(&term, 2).chars().take(29).collect::<String>()
    };
    assert_eq!(line(&app).trim_start_matches('▌').trim(), "");
    app.panes[0].info.title = Some("fixing".into());
    assert_eq!(line(&app).trim_start_matches('▌').trim(), "fixing");
    set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit a.rs");
    assert_eq!(line(&app).trim_start_matches('▌').trim(), "Edit a.rs");
}

#[test]
fn sidebar_shows_todo_progress_before_the_status() {
    let mut app = worktree_app(AgentState::Working, 1);
    set_todos(&mut app, 3, 5);
    set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit a.rs");
    for order in [SidebarOrder::Created, SidebarOrder::Attention] {
        app.sidebar_order = order;
        let screen = render(&app);
        assert!(screen.contains("▰▱▱ 3/5 Edit a.rs"), "{screen}");
    }
}

#[test]
fn sidebar_line_two_ends_with_usage_and_todos_win() {
    let mut app = worktree_app(AgentState::Working, 1);
    set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit a.rs");
    let text = |app: &App, total: usize| -> String {
        sidebar_line2(app, &app.panes[0].info, Span::raw("▌"), 2, total)
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect()
    };
    assert_eq!(text(&app, 33), "▌  Edit a.rs");
    app.panes[0].info.usage = Some(octo_protocol::TokenUsage {
        context: 124_000,
        window: Some(200_000),
        input: 100_000,
        output: 20_000,
        used_percent: None,
    });
    assert_eq!(text(&app, 33), "▌  Edit a.rs            ━━━╌╌ 62%");
    assert_eq!(text(&app, 22), "▌  Edit a.rs ━━━╌╌ 62%");
    set_todos(&mut app, 3, 5);
    assert_eq!(text(&app, 30), "▌  ▰▱▱ 3/5 Edit a.rs ━━━╌╌ 62%");
    assert_eq!(text(&app, 17), "▌  ▰▱▱ 3/5 E… 62%");
    assert_eq!(text(&app, 12), "▌  ▰▱▱ 3/5 …");
}

#[test]
fn sidebar_row_glows_when_an_agent_starts_waiting() {
    let theme = Theme::parse("octo").unwrap();
    let glow = theme.tint(theme.waiting, 0.35).unwrap();
    let mut app = pulsing(theme);
    for order in [SidebarOrder::Created, SidebarOrder::Attention] {
        app.sidebar_order = order;
        let buf = buffer(&app);
        let lit = buf.content().iter().filter(|c| c.bg == glow).count();
        assert!(lit > 20, "{order:?}: {lit}");
    }
    for _ in 0..crate::app::PULSE_FRAMES {
        app.tick();
    }
    assert!(buffer(&app).content().iter().all(|c| c.bg != glow));
}

#[test]
fn pulse_blinks_the_glyph_in_the_default_theme() {
    let mut app = pulsing(Theme::default());
    let (glyph, _) = state_glyph(AgentState::Waiting, 0, &Theme::default());
    let blinks = |app: &App| {
        let buf = buffer(app);
        buf.content()
            .iter()
            .any(|c| c.symbol() == glyph && c.modifier.contains(Modifier::REVERSED))
    };
    assert!(blinks(&app));
    for _ in 0..3 {
        app.tick();
    }
    assert!(!blinks(&app));
}

#[test]
fn sidebar_shows_a_context_gauge() {
    let mut app = worktree_app(AgentState::Working, 1);
    app.panes[0].info.usage = Some(octo_protocol::TokenUsage {
        context: 124_000,
        window: Some(200_000),
        input: 100_000,
        output: 20_000,
        used_percent: None,
    });
    for order in [SidebarOrder::Created, SidebarOrder::Attention] {
        app.sidebar_order = order;
        let screen = render(&app);
        assert!(screen.contains("━━━╌╌ 62%"), "{screen}");
    }
}

#[test]
fn sidebar_hides_a_finished_todo_list() {
    let mut app = worktree_app(AgentState::Working, 1);
    set_todos(&mut app, 5, 5);
    for order in [SidebarOrder::Created, SidebarOrder::Attention] {
        app.sidebar_order = order;
        let term = drawn(&app);
        for y in 0..20 {
            let row = sidebar_line(&term, y);
            assert!(!row.contains("5/5"), "{row}");
        }
    }
}

#[test]
fn sidebar_cuts_the_status_before_the_progress() {
    let mut app = worktree_app(AgentState::Working, 1);
    set_todos(&mut app, 3, 5);
    set_activity(
        &mut app,
        octo_protocol::ActivityKind::Tool,
        &"Edit a very long file name ".repeat(3),
    );
    for order in [SidebarOrder::Created, SidebarOrder::Attention] {
        app.sidebar_order = order;
        let screen = render(&app);
        assert!(screen.contains("▰▱▱ 3/5 Edit"), "{screen}");
        assert!(screen.contains('…'), "{screen}");
    }
}

#[test]
fn sidebar_shows_no_age() {
    let mut app = worktree_app(AgentState::Working, 1);
    app.panes[0].info.state_since = octo_protocol::now_ms() - 3 * 3_600_000;
    set_activity(
        &mut app,
        octo_protocol::ActivityKind::Tool,
        &"修正する".repeat(10),
    );
    let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let buf = term.backend().buffer();
    let row: String = (0..29).map(|x| buf[(x, 2)].symbol()).collect();
    assert!(!row.contains("3h"), "{row}");
    assert!(row.contains('…'), "{row}");
}

#[test]
fn sidebar_glyph_shows_the_reason() {
    use octo_protocol::PrStatus;
    let app = worktree_app(AgentState::Waiting, 1);
    let theme = app.theme();
    let mut info = app.panes[0].info.clone();
    for (kind, glyph) in [
        (None, "●"),
        (Some(ActivityKind::TurnDone), "●"),
        (Some(ActivityKind::Tool), "●"),
        (Some(ActivityKind::Permission), "!"),
        (Some(ActivityKind::Question), "?"),
    ] {
        info.activity = kind.map(|kind| octo_protocol::Activity {
            kind,
            text: String::new(),
        });
        assert_eq!(sidebar_glyph(&app, &info), (glyph, theme.waiting));
    }

    // The wait comes before the pull request.
    let failing = PrStatus {
        state: PrState::Open,
        checks: PrChecks::Failing,
        changes_requested: false,
        approved: false,
    };
    info.pr_status = Some(failing);
    assert_eq!(sidebar_glyph(&app, &info), ("?", theme.waiting));

    // Once the wait is over, what it was about no longer shows.
    info.state = AgentState::Idle;
    assert_eq!(sidebar_glyph(&app, &info), ("⇡", theme.error));
    info.pr_status = Some(PrStatus {
        checks: PrChecks::Passing,
        changes_requested: true,
        ..failing
    });
    assert_eq!(sidebar_glyph(&app, &info), ("⇡", theme.waiting));
    info.pr_status = None;
    assert_eq!(sidebar_glyph(&app, &info), ("○", theme.idle));
}

#[test]
fn sidebar_shows_the_subagent_tree_when_roomy() {
    for order in [SidebarOrder::Attention, SidebarOrder::Created] {
        let mut app = with_subagents();
        app.sidebar_order = order;
        let text = screen(&app, 110, 24);
        let spin = SPINNER[app.frame % SPINNER.len()];
        assert!(text.contains(&format!("├ {spin} Explore · find")), "{text}");
        assert!(text.contains(&format!("└ {spin} Explore · read")), "{text}");
        let sidebar: String = text
            .lines()
            .map(|l| l.chars().take(29).collect::<String>() + "\n")
            .collect();
        assert!(!sidebar.contains('⑂'), "{sidebar}");
    }
}

#[test]
fn sidebar_shows_a_subagent_badge_when_crowded() {
    let app = with_subagents();
    let inner = Rect::new(0, 0, 29, 10);
    assert!(
        !sidebar_rows(&app, inner)
            .iter()
            .any(|r| matches!(r.0, SidebarRow::Subagents(_)))
    );
    // The title takes one row, the status line another.
    let text = screen(&app, 110, 11);
    assert!(!text.contains("Explore"), "{text}");
    let row = text.lines().find(|l| l.contains("agent-3")).unwrap();
    assert!(row.contains("⑂2"), "{text}");
}

#[test]
fn pinned_panes_are_listed_under_their_own_heading() {
    use SidebarRow::{Heading, Pane};
    let mut app = grouped();
    // The waiting agent.
    app.panes[1].info.pinned = true;
    let rows = sidebar_rows(&app, Rect::new(0, 0, 29, 20));
    assert_eq!(rows[0].0, Heading(SidebarGroup::Pinned, 1));
    assert_eq!(rows[1].0, Pane(PaneId(2)));
    assert_eq!(rows[1].1.height, 2);
    assert!(
        !rows
            .iter()
            .any(|(row, _)| matches!(row, Heading(SidebarGroup::NeedsYou, _)))
    );
    assert!(sidebar_line(&drawn(&app), 1).starts_with(" PINNED"));

    let screen = Rect::new(0, 0, 110, 20);
    let inner = sidebar_block().inner(
        layout(screen, app.sidebar_cols(), app.show_bar())
            .sidebar
            .unwrap(),
    );
    let (_, row) = sidebar_rows(&app, inner)[1];
    assert_eq!(
        hit(&app, screen, row.x + 2, row.y),
        Some(Target::Sidebar(PaneId(2)))
    );
}

#[test]
fn pinned_panes_are_flagged_in_the_flat_list() {
    let mut app = many(2);
    app.sidebar_order = SidebarOrder::Created;
    let line = |app: &App| sidebar_entry(app, 1, 2, 29, 1, false)[0].clone();
    let before = line(&app);
    app.panes[1].info.pinned = true;
    let after = line(&app);
    assert_eq!(after.width(), before.width());
    assert!(after.to_string().starts_with(" 2⚑○"), "{after}");

    app.mode = Mode::Prompt(PromptFor::RenamePane(PaneId(2)));
    assert!(line(&app).to_string().starts_with(" 2⚑○"));
}

#[test]
fn pinned_panes_lead_the_rail() {
    let mut app = grouped();
    app.panes[1].info.pinned = true;
    assert_eq!(
        rail(&app, 8)[..2],
        [
            (RailRow::Heading(SidebarGroup::Pinned, 1), 0),
            (RailRow::Pane(PaneId(2)), 1),
        ]
    );
    // Too short for every agent: the counts go by state.
    assert_eq!(
        rail(&app, 3)[0],
        (RailRow::Summary(SidebarGroup::NeedsYou, 1), 0)
    );
}

#[test]
fn grouped_sidebar_takes_the_roomiest_layout_that_fits() {
    use SidebarGroup::{NeedsYou, Quiet, Working};
    use SidebarRow::{Heading, Pane};
    let app = grouped();
    let rows = |height| {
        sidebar_rows(&app, Rect::new(0, 0, 29, height))
            .into_iter()
            .map(|(row, r)| (row, r.y, r.height))
            .collect::<Vec<_>>()
    };
    let full = |blank: u16| {
        vec![
            (Heading(NeedsYou, 1), 0, 1),
            (Pane(PaneId(2)), 1, 2),
            (Heading(Working, 1), 3 + blank, 1),
            (Pane(PaneId(3)), 4 + blank, 2),
            (Heading(Quiet, 1), 6 + 2 * blank, 1),
            (Pane(PaneId(1)), 7 + 2 * blank, 2),
        ]
    };
    assert_eq!(rows(11), full(1));
    assert_eq!(rows(10), full(0));
    assert_eq!(rows(9), full(0));
    let lines = [
        Heading(NeedsYou, 1),
        Pane(PaneId(2)),
        Heading(Working, 1),
        Pane(PaneId(3)),
        Heading(Quiet, 1),
        Pane(PaneId(1)),
    ];
    let one_each = |rows: &[SidebarRow]| {
        rows.iter()
            .zip(0..)
            .map(|(&row, y)| (row, y, 1))
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(8), one_each(&lines));
    assert_eq!(rows(6), one_each(&lines));
    assert_eq!(
        rows(5),
        one_each(&[Pane(PaneId(2)), Pane(PaneId(3)), Pane(PaneId(1))])
    );
    // The focused pane is last in the list.
    assert_eq!(app.focused(), Some(PaneId(1)));
    assert_eq!(rows(2), one_each(&[Pane(PaneId(3)), Pane(PaneId(1))]));
}

#[test]
fn focusing_an_agent_moves_no_sidebar_rows() {
    let mut app = many(4);
    app.panes[3].info.branch = Some("fix".into());
    app.sidebar_order = SidebarOrder::Attention;
    app.tick();
    let select = |app: &mut App, id| {
        while app.focused() != Some(PaneId(id)) {
            app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
            app.on_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
        }
    };
    for height in [20, 9, 8, 5] {
        let inner = Rect::new(0, 0, 29, height);
        select(&mut app, 1);
        let before = sidebar_rows(&app, inner);
        select(&mut app, 4);
        assert_eq!(sidebar_rows(&app, inner), before);
    }
}

#[test]
fn sidebar_shows_the_folder_of_a_shell() {
    let mut app = many(1);
    app.home = Some("/home/u".into());
    app.panes[0].info.command = vec!["sh".into()];
    app.panes[0].info.cwd = Some("/home/u/code/octo".into());
    app.panes[0].info.title = Some("u@host".into());
    let line = |app: &App, total| {
        let line = sidebar_line2(app, &app.panes[0].info, Span::raw(" "), 2, total);
        line.to_string().trim().to_owned()
    };
    assert_eq!(line(&app, 29), "~/code/octo");
    // A long path keeps its end.
    assert_eq!(line(&app, 9), "…/octo");
    // An agent started by hand in the shell reports what it does.
    set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit a.rs");
    assert_eq!(line(&app, 29), "Edit a.rs");
    // An agent shows its title.
    app.panes[0].info.activity = None;
    app.panes[0].info.command = vec!["claude".into()];
    assert_eq!(line(&app, 29), "u@host");
}
