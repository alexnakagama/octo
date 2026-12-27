use super::*;

#[test]
fn a_pane_shows_its_issue_until_it_has_a_pull_request() {
    let mut app = two_agent_app();
    app.panes[0].info.issue = Some(142);
    let text = screen(&app, 120, 24);
    assert!(text.contains("#142"), "{text}");
}

#[test]
fn marks_restored_panes() {
    let mut app = worktree_app(AgentState::Idle, 1);
    assert!(!render(&app).contains('↻'));
    app.panes[0].info.restored = true;
    // Once in the sidebar, once in the pane header.
    assert_eq!(render(&app).matches("↻ claude").count(), 2);
}

#[test]
fn view_shows_the_queued_prompts() {
    let mut app = worktree_app(AgentState::Working, 1);
    app.panes[0].info.command = vec!["claude".into()];
    app.panes[0].info.queued = vec!["run the tests".into(), "commit".into()];
    // The sidebar and the tile header.
    let text = screen(&app, 100, 24);
    assert!(text.matches("✉ 2").count() >= 2, "{text}");

    app.mode = Mode::Overview { selected: 0 };
    let text = screen(&app, 100, 24);
    assert!(text.contains("✉ 2"), "{text}");

    app.overview_cols = 1;
    let text = screen(&app, 80, 20);
    assert!(text.contains("✉ run the tests"), "{text}");

    press(&mut app, KeyCode::Char('r'));
    let text = screen(&app, 80, 20);
    assert!(text.contains("queue for claude"), "{text}");
    assert!(text.contains("enter queue  esc cancel"), "{text}");
    // Too short for a card.
    let text = screen(&app, 80, 7);
    assert!(text.contains("queue for claude"), "{text}");
}

#[test]
fn header_shows_the_todo_count_before_the_activity() {
    let mut app = worktree_app(AgentState::Working, 1);
    set_todos(&mut app, 3, 5);
    set_activity(
        &mut app,
        octo_protocol::ActivityKind::Tool,
        "Edit src/main.rs",
    );
    assert!(render(&app).contains("working · +1 −3 ▰▰▰▰▰ · 3/5 · Edit src/main.rs"));
}

#[test]
fn header_drops_the_todo_count_when_narrow() {
    let mut app = worktree_app(AgentState::Working, 1);
    set_todos(&mut app, 3, 5);
    let mut term = Terminal::new(TestBackend::new(22, 10)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    assert!(!row_text(&term, 0).contains('3'), "{}", row_text(&term, 0));
}

#[test]
fn header_shows_the_subagent_count_before_the_activity() {
    let mut app = worktree_app(AgentState::Working, 1);
    set_todos(&mut app, 3, 5);
    set_subagents(&mut app, 2);
    set_activity(
        &mut app,
        octo_protocol::ActivityKind::Tool,
        "Edit src/main.rs",
    );
    assert!(render(&app).contains("working · +1 −3 ▰▰▰▰▰ · 3/5 · ⑂2 · Edit src/main.rs"));
}

#[test]
fn header_shows_activity() {
    let mut app = worktree_app(AgentState::Working, 1);
    assert!(!render(&app).contains("Edit src/main.rs"));
    set_activity(
        &mut app,
        octo_protocol::ActivityKind::Tool,
        "Edit src/main.rs",
    );
    assert!(render(&app).contains("working · +1 −3 ▰▰▰▰▰ · Edit src/main.rs"));
}

#[test]
fn header_keeps_the_branch_when_the_activity_is_long() {
    let mut app = worktree_app(AgentState::Working, 1);
    set_activity(
        &mut app,
        octo_protocol::ActivityKind::Tool,
        &"Edit src/main.rs ".repeat(20),
    );
    let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let row = row_text(&term, 0);
    assert!(row.ends_with("… octo/x "), "{row}");
}

#[test]
fn header_drops_the_place_when_narrow() {
    let mut app = worktree_app(AgentState::Working, 1);
    app.panes[0].info.branch = Some("octo/feature-x".into());
    let header = |cols| {
        let mut term = Terminal::new(TestBackend::new(cols, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        row_text(&term, 0)
    };
    assert!(header(36).ends_with(" …o/feature-x "), "{}", header(36));
    assert!(!header(28).contains("feature"), "{}", header(28));
}

#[test]
fn header_shows_the_changes_after_the_state() {
    let mut app = worktree_app(AgentState::Working, 12);
    set_todos(&mut app, 3, 5);
    set_subagents(&mut app, 2);
    set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit");
    assert!(render(&app).contains("working · +12 −3 ▰▰▰▰▰ · 3/5 · ⑂2 · Edit"));
}

#[test]
fn header_hides_zero_changes() {
    let mut app = worktree_app(AgentState::Working, 0);
    app.panes[0].info.changes = Some(stat(0, 0));
    set_activity(&mut app, octo_protocol::ActivityKind::Tool, "Edit");
    assert!(render(&app).contains("working · Edit"));
}

#[test]
fn header_cues_the_focused_tile() {
    let mut app = many(2);
    app.splits
        .as_mut()
        .unwrap()
        .split(PaneId(1), crate::split::Dir::Right, PaneId(2));
    let mut term = Terminal::new(TestBackend::new(110, 10)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let tiles = tile_areas(
        &app,
        layout(term.backend().buffer().area, Some(SIDEBAR_WIDTH), false).main,
    );
    let cell = |x: u16| &term.backend().buffer()[(x, 0)];
    let (on, off) = (tiles[0].1.x, tiles[1].1.x);
    assert_eq!(cell(on).symbol(), "▌");
    assert_eq!(cell(on).fg, app.theme().accent);
    assert!(cell(on + 5).modifier.contains(Modifier::BOLD));
    assert_eq!(cell(off).symbol(), " ");
    assert_eq!(cell(off + 5).fg, app.theme().tab);
    assert!(!cell(off + 5).modifier.contains(Modifier::BOLD));
}

#[test]
fn draws_the_diff_view() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.on_server(ServerMsg::Diff {
        pane: PaneId(1),
        text: "@@ -1 +1 @@\n-old\n+\tnew\n".into(),
        truncated: true,
    });
    let text = render(&app);
    assert!(text.contains("⋯"));
    assert!(!text.contains("@@"), "{text}");
    assert!(text.contains("-old"));
    assert!(text.contains("+    new"));
    assert!(text.contains("DIFF (truncated)"));
}

#[test]
fn draws_cursor_range_gutter_and_comments() {
    let mut app = worktree_app(AgentState::Idle, 1);
    command(&mut app, 'v');
    app.on_server(ServerMsg::Diff {
        pane: PaneId(1),
        text: "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1,2 @@\n-old\n+new\n+more\n".into(),
        truncated: false,
    });
    let buffer = |app: &App| {
        let mut term = Terminal::new(TestBackend::new(110, 12)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        term
    };
    let find = |term: &Terminal<TestBackend>, what: &str| {
        (0..12u16)
            .find_map(|y| {
                let row = row_text(term, y);
                row.find(what).map(|i| (row[..i].chars().count() as u16, y))
            })
            .unwrap_or_else(|| panic!("no {what}"))
    };
    let theme = app.theme();

    let term = buffer(&app);
    for part in ["c comment", "s send", "R refresh"] {
        find(&term, part);
    }
    let cell = |term: &Terminal<TestBackend>, at: (u16, u16)| term.backend().buffer()[at].clone();
    let hunk = find(&term, "⋯");
    let drawn: String = (0..12).map(|y| row_text(&term, y)).collect();
    for noise in ["diff --git", "--- a/a", "+++ b/a", "@@"] {
        assert!(!drawn.contains(noise), "{drawn}");
    }
    assert_eq!(cell(&term, find(&term, "-old")).fg, theme.error);
    assert_eq!(cell(&term, find(&term, "+new")).fg, theme.ok);
    let first = find(&term, "▾ a");
    assert_eq!(cell(&term, first).bg, theme.selection);
    assert_ne!(cell(&term, hunk).bg, theme.selection);

    // A comment on the two added lines.
    for code in [KeyCode::Char('G'), KeyCode::Char('k'), KeyCode::Char(' ')] {
        press(&mut app, code);
    }
    press(&mut app, KeyCode::Char('j'));
    let term = buffer(&app);
    for added in ["+new", "+more"] {
        assert_eq!(cell(&term, find(&term, added)).bg, theme.selection);
    }
    for c in "cwhy".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    press(&mut app, KeyCode::Enter);
    let term = buffer(&app);
    for added in ["+new", "+more"] {
        let (x, y) = find(&term, added);
        // Left of the sign: the dot, the number and a space.
        let gutter = cell(&term, (x - 5, y));
        assert_eq!((gutter.symbol(), gutter.fg), ("●", theme.accent));
    }
    let status = row_text(&term, 11);
    assert!(status.contains("DIFF · 1 comment  why"), "{status}");
    assert!(!status.contains("refresh"), "{status}");

    // Once the code is gone the comment sits on the file, as outdated.
    app.on_server(ServerMsg::Diff {
        pane: PaneId(1),
        text: "diff --git a/a b/a\n@@ -1 +1 @@\n-old\n+other\n".into(),
        truncated: false,
    });
    press(&mut app, KeyCode::Char('g'));
    let term = buffer(&app);
    let (x, y) = find(&term, "▾ a");
    assert_eq!(cell(&term, (x - 1, y)).fg, theme.warn);
    assert!(row_text(&term, 11).contains("(outdated) why"));
}

#[test]
fn draws_folded_diff_rows_badge_and_marks() {
    let mut app = worktree_app(AgentState::Idle, 1);
    command(&mut app, 'v');
    app.on_server(ServerMsg::Diff {
        pane: PaneId(1),
        text: "diff --git a/a b/a\n@@ -1 +1,2 @@\n-old\n+new\n+more\n\
               diff --git a/b b/b\n@@ -1 +1 @@\n-was\n+is\n"
            .into(),
        truncated: false,
    });
    // A comment deep in the first file, which `v` then folds.
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('j'));
    for code in "cwhy".chars() {
        press(&mut app, KeyCode::Char(code));
    }
    press(&mut app, KeyCode::Enter);
    let render = |app: &App| {
        let mut term = Terminal::new(TestBackend::new(110, 12)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        term
    };
    let find = |term: &Terminal<TestBackend>, what: &str| {
        (0..12u16).find_map(|y| {
            let row = row_text(term, y);
            row.find(what).map(|i| (row[..i].chars().count() as u16, y))
        })
    };
    let theme = app.theme();

    let status = row_text(&render(&app), 11);
    assert!(!status.contains("viewed ·"), "{status}");
    press(&mut app, KeyCode::Char('v'));
    let term = render(&app);
    let cell = |at: (u16, u16)| term.backend().buffer()[at].clone();
    let (x, y) = find(&term, "▸ ✓ a  +2 −1").expect("fold row");
    assert_eq!(
        (cell((x - 1, y)).symbol(), cell((x - 1, y)).fg),
        ("●", theme.accent)
    );
    assert_eq!(cell((x, y)).fg, theme.muted);
    assert_eq!(cell(find(&term, "+2 −1").unwrap()).fg, theme.ok);
    assert_eq!(cell(find(&term, "−1").unwrap()).fg, theme.error);
    assert!(find(&term, "+more").is_none());
    // The next file follows, with the cursor on it.
    let next = find(&term, "▾ b  +1 −1").expect("second file");
    assert_eq!(next.1, y + 1);
    assert_eq!(cell(next).bg, theme.selection);
    assert_ne!(cell((x, y)).bg, theme.selection);
    let status = row_text(&term, 11);
    assert!(
        status.contains("DIFF · 1/2 viewed · 1 comment "),
        "{status}"
    );
    for hint in ["[ ] file", "v viewed"] {
        assert!(status.contains(hint), "{status}");
    }

    press(&mut app, KeyCode::Char('k'));
    let term = render(&app);
    let at = find(&term, "▸ ✓ a").expect("fold row");
    assert_eq!(term.backend().buffer()[at].bg, theme.selection);
}

#[test]
fn search_highlights_the_focused_pane_only() {
    let mut app = two_agent_app();
    let id = app.focused().unwrap();
    for pane in [1, 2] {
        app.on_server(ServerMsg::Snapshot {
            pane: PaneId(pane),
            seq: 1,
            size: Size { rows: 3, cols: 10 },
            data: b"zq zq".to_vec(),
        });
    }
    command(&mut app, '[');
    for code in [KeyCode::Char('/'), KeyCode::Char('z'), KeyCode::Char('q')] {
        press(&mut app, code);
    }
    let theme = app.theme();
    let buf = buffer(&app);
    let found: Vec<Color> = buf
        .content()
        .windows(2)
        .filter(|w| w[0].symbol() == "z" && w[1].symbol() == "q")
        .map(|w| w[0].bg)
        .filter(|&bg| bg == theme.accent || bg == theme.selection)
        .collect();
    assert_eq!(app.focused(), Some(id));
    // The older match is plain, the newest is the current one.
    assert_eq!(found, [theme.selection, theme.accent]);
}

#[test]
fn exit_card_lines_cover_code_signal_and_unknown_spawn() {
    let theme = Theme::default();
    let text = |lines: Vec<Line<'static>>| -> Vec<String> {
        lines.iter().map(|l| l.to_string()).collect()
    };
    let mut info = many(1).panes[0].info.clone();
    info.command = vec!["sh".into()];
    info.spawned_at = 1_000_000;
    info.state_since = 1_000_000 + 42 * 60_000;
    let now = info.state_since + 3 * 60_000;

    info.state = AgentState::Exited { code: Some(0) };
    assert_eq!(
        text(exit_card_lines(&info, now, "ctrl+b", 80, &theme)),
        [
            "✔ finished",
            "ran 42m · exited 3m ago",
            "r restart · ctrl+b x close"
        ]
    );
    info.state = AgentState::Exited { code: Some(2) };
    assert_eq!(
        exit_card_lines(&info, now, "ctrl+b", 80, &theme)[0].to_string(),
        "✘ exit code 2"
    );
    info.state = AgentState::Exited { code: None };
    assert_eq!(
        exit_card_lines(&info, now, "ctrl+b", 80, &theme)[0].to_string(),
        "✘ killed by signal"
    );
    info.spawned_at = 0;
    let l = text(exit_card_lines(&info, now, "ctrl+b", 80, &theme));
    assert_eq!(l[1], "exited 3m ago");
}

#[test]
fn exit_card_hint_offers_resume_for_claude_and_shortens_when_narrow() {
    let theme = Theme::default();
    let mut info = many(1).panes[0].info.clone();
    info.state = AgentState::Exited { code: Some(0) };
    info.command = vec!["/usr/bin/claude".into()];
    let hint = |info: &PaneInfo, width| {
        let lines = exit_card_lines(info, 0, "ctrl+b", width, &theme);
        lines.last().map(ToString::to_string).unwrap_or_default()
    };
    assert_eq!(hint(&info, 80), "r resume · R fresh · ctrl+b x close");
    assert_eq!(hint(&info, EXIT_CARD_MIN.0), "r resume · R new");
    info.command = vec!["codex".into()];
    assert_eq!(hint(&info, 80), "r restart · ctrl+b x close");
    assert_eq!(hint(&info, EXIT_CARD_MIN.0), "r restart");
}

fn exited_app(code: Option<u32>, w: u16, h: u16) -> (App, Terminal<TestBackend>) {
    let mut app = many(1);
    let now = octo_protocol::now_ms();
    let info = &mut app.panes[0].info;
    info.state = AgentState::Exited { code };
    info.spawned_at = now - 45 * 60_000;
    info.state_since = now - 3 * 60_000;
    let (rows, cols) = (h, w);
    let mut data = String::new();
    for i in 0..40 {
        data.push_str(&format!("line {i}\r\n"));
    }
    app.panes[0]
        .mirror
        .reset(octo_protocol::Size { rows, cols }, 1, data.as_bytes());
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    (app, term)
}

fn all_text(term: &Terminal<TestBackend>) -> String {
    let h = term.backend().buffer().area.height;
    (0..h)
        .map(|y| row_text(term, y))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn exit_card_shows_for_code_zero_error_and_signal() {
    for (code, want) in [
        (Some(0), "✔ finished"),
        (Some(3), "✘ exit code 3"),
        (None, "✘ killed by signal"),
    ] {
        let (_, term) = exited_app(code, 110, 20);
        let text = all_text(&term);
        assert!(text.contains(want), "{want}: {text}");
        assert!(text.contains("ran 42m"), "{text}");
    }
}

#[test]
fn exit_card_hides_when_scrolled_back() {
    let (mut app, _) = exited_app(Some(0), 110, 20);
    app.panes[0].mirror.scroll_to(5);
    let mut term = Terminal::new(TestBackend::new(110, 20)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    assert!(!all_text(&term).contains("finished"));
}

#[test]
fn exit_card_hides_in_a_tiny_tile() {
    let (_, term) = exited_app(Some(0), 110, 20);
    assert!(all_text(&term).contains("finished"));
    let mut app = many(1);
    app.panes[0].info.state = AgentState::Exited { code: Some(0) };
    let mut term = Terminal::new(TestBackend::new(60, 6)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    assert!(!all_text(&term).contains("finished"));
}

#[test]
fn pane_header_pulses() {
    let theme = Theme::parse("octo").unwrap();
    let glow = theme.tint(theme.waiting, 0.35).unwrap();
    let buf = buffer(&pulsing(theme));
    // Past the sidebar, so only the header can be lit.
    let lit = (50..110).filter(|x| (0..24).any(|y| buf[(*x, y)].bg == glow));
    assert_eq!(lit.count(), 60);
}
