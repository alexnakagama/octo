use super::*;

#[test]
fn rail_rows_group_with_blank_rows_first_to_go() {
    use RailRow::{Heading, Pane, Summary};
    use SidebarGroup::{NeedsYou, Quiet, Working};
    let app = grouped();
    let full = |blank: u16| {
        vec![
            (Heading(NeedsYou, 1), 0),
            (Pane(PaneId(2)), 1),
            (Heading(Working, 1), 2 + blank),
            (Pane(PaneId(3)), 3 + blank),
            (Heading(Quiet, 1), 4 + 2 * blank),
            (Pane(PaneId(1)), 5 + 2 * blank),
        ]
    };
    assert_eq!(rail(&app, 8), full(1));
    assert_eq!(rail(&app, 7), full(0));
    assert_eq!(rail(&app, 6), full(0));
    let summary = vec![
        (Summary(NeedsYou, 1), 0),
        (Summary(Working, 1), 1),
        (Summary(Quiet, 1), 2),
    ];
    assert_eq!(rail(&app, 5), summary);
    assert_eq!(rail(&app, 2), summary[..2]);
    assert_eq!(rail(&app, 0), []);
}

#[test]
fn rail_rows_list_in_creation_order_under_a_total() {
    use RailRow::{Pane, Summary, Total};
    use SidebarGroup::{NeedsYou, Quiet, Working};
    let mut app = grouped();
    app.sidebar_order = SidebarOrder::Created;
    assert_eq!(
        rail(&app, 4),
        [
            (Total(3), 0),
            (Pane(PaneId(1)), 1),
            (Pane(PaneId(2)), 2),
            (Pane(PaneId(3)), 3),
        ]
    );
    assert_eq!(
        rail(&app, 3),
        [
            (Summary(NeedsYou, 1), 0),
            (Summary(Working, 1), 1),
            (Summary(Quiet, 1), 2),
        ]
    );
}

#[test]
fn rail_rows_are_empty_without_agents() {
    let mut app = many(0);
    for order in [SidebarOrder::Created, SidebarOrder::Attention] {
        app.sidebar_order = order;
        assert_eq!(rail(&app, 10), []);
    }
}

/// The first `n` rows of the rail under its title row, border included.
fn rail_text(term: &Terminal<TestBackend>, n: u16) -> Vec<String> {
    (1..=n)
        .map(|y| row_text(term, y).chars().take(5).collect())
        .collect()
}

#[test]
fn rail_draws_the_groups() {
    let mut app = grouped();
    app.frame = 0;
    let term = narrow(&app, 12);
    assert_eq!(
        rail_text(&term, 8),
        [
            " 1  │",
            " ●  │",
            "    │",
            " 1  │",
            " ⠋  │",
            "    │",
            " 1  │",
            "▌○  │",
        ]
    );
}

#[test]
fn rail_shows_why_an_agent_waits() {
    let mut app = grouped();
    app.frame = 0;
    let waiting = |p: &&mut PaneEntry| p.info.state == AgentState::Waiting;
    let p = app.panes.iter_mut().find(waiting).unwrap();
    p.info.activity = Some(octo_protocol::Activity {
        kind: ActivityKind::Permission,
        text: "Run cargo publish".into(),
    });
    assert_eq!(rail_text(&narrow(&app, 12), 2), [" 1  │", " !  │"]);
}

#[test]
fn rail_draws_the_flat_list_under_its_total() {
    let mut app = grouped();
    app.sidebar_order = SidebarOrder::Created;
    app.frame = 0;
    let term = narrow(&app, 12);
    assert_eq!(rail_text(&term, 4), [" 3  │", "▌○  │", " ●  │", " ⠋  │"]);
}

#[test]
fn rail_draws_the_focused_mark_and_background() {
    let mut app = grouped();
    app.frame = 0;
    let term = narrow(&app, 12);
    let buf = term.backend().buffer();
    let theme = app.theme();
    assert_eq!(buf[(0, 8)].symbol(), "▌");
    assert_eq!(buf[(0, 8)].fg, theme.accent);
    for x in 0..4 {
        assert_eq!(buf[(x, 8)].bg, theme.selection);
        assert_eq!(buf[(x, 2)].bg, theme.base);
    }
}

#[test]
fn rail_draws_a_summary_when_short() {
    let mut app = grouped();
    app.frame = 0;
    let term = narrow(&app, 7);
    assert_eq!(rail_text(&term, 3), [" ●1 │", " ⠋1 │", " ○1 │"]);
    let theme = app.theme();
    assert_eq!(term.backend().buffer()[(1, 1)].fg, theme.waiting);
    assert_eq!(term.backend().buffer()[(1, 3)].fg, theme.muted);
}

#[test]
fn rail_hit_finds_agents() {
    let app = grouped();
    let screen = Rect::new(0, 0, 50, 12);
    for (y, id) in [(2, 2), (5, 3), (8, 1)] {
        for x in 0..4 {
            assert_eq!(hit(&app, screen, x, y), Some(Target::Sidebar(PaneId(id))));
        }
    }
    // The title row, the counts, a blank row and the border.
    for (x, y) in [(0, 0), (1, 1), (1, 3), (1, 4), (4, 2)] {
        assert_eq!(hit(&app, screen, x, y), None, "{x},{y}");
    }
}

#[test]
fn rail_renames_in_a_dialog() {
    let mut app = many(1);
    command(&mut app, 'r');
    assert!(!screen(&app, 110, 20).contains("rename agent"));
    assert!(screen(&app, 50, 20).contains("rename agent"));
}

#[test]
fn rail_toggles_with_prefix_s() {
    let mut app = many(1);
    let border = |app: &App| {
        let term = drawn(app);
        row_text(&term, 1).chars().position(|c| c == '│')
    };
    assert_eq!(border(&app), Some(29));
    command(&mut app, 's');
    assert_eq!(border(&app), Some(4));
    command(&mut app, 's');
    assert_eq!(border(&app), Some(29));
}
