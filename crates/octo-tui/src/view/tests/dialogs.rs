use super::*;

#[test]
fn merge_dialog_drops_the_pr_line_once_it_is_merged_or_closed() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.panes[0].info.pr = pull_request(7);
    app.mode = Mode::Confirm(Pending::Discard(PaneId(1)));
    for (state, stays) in [
        (PrState::Open, true),
        (PrState::Merged, false),
        (PrState::Closed, false),
    ] {
        app.panes[0].info.pr_status = pr_status(state, PrChecks::None, false);
        let text = screen(&app, 80, 24);
        assert_eq!(text.contains("stays open"), stays, "{text}");
    }
}

#[test]
fn clean_up_dialog_names_the_branch_and_unsent_comments() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.panes[0].info.pr = pull_request(7);
    app.panes[0].info.pr_status = pr_status(PrState::Merged, PrChecks::Passing, false);
    app.drafts.insert(
        PaneId(1),
        vec![Comment {
            path: "a".into(),
            lines: None,
            quote: Vec::new(),
            text: "note".into(),
            rows: (0, 0),
            outdated: false,
        }],
    );
    app.mode = Mode::Confirm(Pending::CleanUpPr(PaneId(1)));
    let text = screen(&app, 80, 24);
    assert!(text.contains("octo/x"), "{text}");
    assert!(text.contains("PR #7 is merged."), "{text}");
    assert!(text.contains("1 unsent comment will be lost"), "{text}");
    assert!(!text.contains("stays open"), "{text}");
}

#[test]
fn merge_dialog_shows_the_pr_stays_open() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.panes[0].info.pr = pull_request(7);
    for pending in [Pending::Merge(PaneId(1)), Pending::Discard(PaneId(1))] {
        app.mode = Mode::Confirm(pending);
        let text = screen(&app, 80, 24);
        assert!(text.contains("PR #7 stays open on GitHub."), "{text}");
    }
}

#[test]
fn confirm_names_the_base_and_the_first_conflicts() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.panes[0].info.base = base(1, &["a.rs", "b.rs", "c.rs", "d.rs", "e.rs"]);
    app.mode = Mode::Confirm(Pending::Update(PaneId(1)));
    let text = screen(&app, 80, 24);
    for part in ["update from main", "y update  esc cancel"] {
        assert!(text.contains(part), "missing {part} in\n{text}");
    }
    app.mode = Mode::Confirm(Pending::Resolve(PaneId(1)));
    let text = screen(&app, 80, 24);
    for part in ["send conflicts to agent", "c.rs", "and 2 more", "y send"] {
        assert!(text.contains(part), "missing {part} in\n{text}");
    }
    assert!(!text.contains("d.rs"), "{text}");
}

#[test]
fn draws_the_end_of_a_long_prompt() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.mode = Mode::Prompt(PromptFor::Comment);
    app.input = format!("start {} end", "x".repeat(100));
    let text = screen(&app, 40, 10);
    let status = text.lines().last().unwrap();
    assert!(status.starts_with(" COMMENT  …"), "{status}");
    assert!(status.contains("x end▏"), "{status}");
}

#[test]
fn confirm_asks_before_merging_or_discarding() {
    let mut app = worktree_app(AgentState::Idle, 1);
    command(&mut app, 'm');
    let text = screen(&app, 80, 24);
    for part in [
        "merge branch",
        "octo/x  +1 −3",
        "base branch",
        "y merge  esc cancel",
    ] {
        assert!(text.contains(part), "missing {part} in\n{text}");
    }
    assert!(!text.contains("working."));
    let status = text.lines().last().unwrap();
    assert!(status.contains("y merge  esc cancel"), "{status}");

    let mut app = worktree_app(AgentState::Working, 1);
    command(&mut app, 'X');
    let text = screen(&app, 80, 24);
    for part in [
        "The agent is working.",
        "discard worktree",
        "uncommitted work",
        "y discard",
    ] {
        assert!(text.contains(part), "missing {part} in\n{text}");
    }
}

#[test]
fn confirm_warns_about_unsent_comments() {
    for (key, count, warning) in [
        ('m', 1, "1 unsent comment will be lost"),
        ('X', 2, "2 unsent comments will be lost"),
    ] {
        let mut app = worktree_app(AgentState::Working, 1);
        command(&mut app, 'v');
        app.on_server(ServerMsg::Diff {
            pane: PaneId(1),
            text: "diff --git a/a b/a\n@@ -0,0 +1 @@\n+one\n".into(),
            truncated: false,
        });
        for _ in 0..count {
            // A range always adds a comment instead of editing one.
            for c in " cx".chars() {
                press(&mut app, KeyCode::Char(c));
            }
            press(&mut app, KeyCode::Enter);
        }
        press(&mut app, KeyCode::Char('q'));
        command(&mut app, key);
        let text = screen(&app, 80, 24);
        for part in [warning, "The agent is working.", "esc cancel"] {
            assert!(text.contains(part), "missing {part} in\n{text}");
        }
    }
}

#[test]
fn confirm_colors_destructive_actions() {
    let app = worktree_app(AgentState::Idle, 1);
    let theme = app.theme();
    let pane = PaneId(1);
    for (pending, color) in [
        (Pending::Merge(pane), theme.accent),
        (Pending::ClosePane(pane), theme.warn),
        (Pending::Discard(pane), theme.error),
        (Pending::CloseWorkspace(WorkspaceId(1)), theme.error),
        (Pending::Quit, theme.error),
    ] {
        let mut app = worktree_app(AgentState::Idle, 1);
        app.mode = Mode::Confirm(pending);
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let buf = term.backend().buffer();
        let corner = buf.content().iter().find(|c| c.symbol() == "╭");
        assert_eq!(corner.unwrap().fg, color, "{pending:?}");
    }
}

#[test]
fn confirm_fits_a_tiny_screen() {
    let mut app = worktree_app(AgentState::Working, 1);
    app.panes[0].info.branch = Some(format!("octo/{}-end", "long".repeat(30)));
    app.mode = Mode::Confirm(Pending::Discard(PaneId(1)));
    for w in [1, 4, 12, 40] {
        for h in 1..12 {
            screen(&app, w, h);
        }
    }
    assert!(screen(&app, 80, 24).contains("-end  +1 −3"));
    // The keys outlast the text above them.
    assert!(screen(&app, 40, 5).contains("y discard"));
}

#[test]
fn fade_mutes_panes_behind_a_dialog() {
    let mut app = two_agent_app();
    let muted = app.theme().muted;
    let before = buffer(&app);
    command(&mut app, 'q');
    let after = buffer(&app);
    // The sidebar and the pane are left of and above the dialog.
    for y in 0..5 {
        for x in 0..110 {
            let (old, new) = (&before[(x, y)], &after[(x, y)]);
            assert_eq!(new.symbol(), old.symbol(), "({x}, {y})");
            assert_eq!(new.bg, old.bg, "({x}, {y})");
            assert_eq!(new.fg, muted, "({x}, {y})");
            assert!(!new.modifier.contains(Modifier::BOLD), "({x}, {y})");
        }
    }
}

#[test]
fn agent_menu_opens_below_the_pointer_and_fits_the_screen() {
    let mut app = with_bar();
    let screen = Rect::new(0, 0, 120, 20);
    let mut open = |col, row| {
        app.mode = Mode::Menu {
            on: MenuFor::Pane {
                pane: PaneId(1),
                col,
                row,
            },
            selected: 0,
        };
        let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        (term, hit(&app, screen, col, row + 2))
    };
    let (term, target) = open(5, 2);
    assert!(row_text(&term, 4).contains("Rename"));
    assert!(row_text(&term, 5).contains("Pin"));
    assert!(row_text(&term, 6).contains("Close"));
    assert_eq!(target, None, "the left border");
    // In the corner it moves up and left: rows 15 to 19, the last 10 columns.
    let (term, _) = open(119, 18);
    assert!(row_text(&term, 16).contains("Rename"));
    assert!(row_text(&term, 18).contains("Close"));
    assert_eq!(hit(&app, screen, 112, 16), Some(Target::MenuItem(0)));
    assert_eq!(hit(&app, screen, 112, 18), Some(Target::MenuItem(2)));
}

#[test]
fn workspace_menu_hangs_below_its_entry() {
    let mut app = with_bar();
    let screen = Rect::new(0, 0, 120, 20);
    let target = hit(&app, screen, 2, 0);
    let ev = ratatui::crossterm::event::MouseEvent {
        kind: ratatui::crossterm::event::MouseEventKind::Down(
            ratatui::crossterm::event::MouseButton::Left,
        ),
        column: 2,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    app.on_mouse(ev, target);
    let release = ratatui::crossterm::event::MouseEvent {
        kind: ratatui::crossterm::event::MouseEventKind::Up(
            ratatui::crossterm::event::MouseButton::Left,
        ),
        ..ev
    };
    app.on_mouse(release, target);
    assert!(matches!(app.mode, Mode::Menu { .. }));
    // Border on row 1, entries on rows 2 and 3.
    assert_eq!(hit(&app, screen, 2, 2), Some(Target::MenuItem(0)));
    assert_eq!(hit(&app, screen, 2, 3), Some(Target::MenuItem(1)));
    assert_eq!(hit(&app, screen, 2, 1), None);
    assert_eq!(hit(&app, screen, 60, 10), Some(Target::MenuOutside));
    let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    assert!(row_text(&term, 2).contains("Rename"));
    assert!(row_text(&term, 3).contains("Close"));
}
