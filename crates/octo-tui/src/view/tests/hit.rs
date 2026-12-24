use super::*;

/// Sends a left button event at `column` on a screen of `width` columns,
/// with what is under it.
fn point(
    app: &mut App,
    width: u16,
    kind: fn(MouseButton) -> MouseEventKind,
    column: u16,
) -> Vec<Action> {
    let target = hit(app, Rect::new(0, 0, width, 20), column, 5);
    let ev = MouseEvent {
        kind: kind(MouseButton::Left),
        column,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    app.on_mouse(ev, target)
}

#[test]
fn sidebar_edge_drag_resizes_and_saves() {
    let mut app = two_agent_app();
    let edge = hit(&app, Rect::new(0, 0, 120, 20), 29, 5);
    assert_eq!(edge, Some(Target::SidebarEdge { max: 80 }));
    point(&mut app, 120, MouseEventKind::Down, 29);
    assert!(point(&mut app, 120, MouseEventKind::Drag, 44).is_empty());
    assert_eq!(app.sidebar_width, 45);
    point(&mut app, 120, MouseEventKind::Drag, 119);
    assert_eq!(app.sidebar_width, 80);
    point(&mut app, 120, MouseEventKind::Drag, 15);
    assert_eq!(app.sidebar_width, SIDEBAR_MIN);
    point(&mut app, 120, MouseEventKind::Drag, 39);
    let actions = point(&mut app, 120, MouseEventKind::Up, 39);
    assert_eq!(actions, vec![Action::SaveSidebarWidth(40)]);
    assert!(app.sidebar_resize.is_none());

    // A lost release saves nothing, and the next press starts over.
    point(&mut app, 120, MouseEventKind::Down, 39);
    point(&mut app, 120, MouseEventKind::Drag, 49);
    assert!(point(&mut app, 120, MouseEventKind::Down, 49).is_empty());
    assert_eq!(app.sidebar_resize.map(|r| r.start), Some(50));
}

#[test]
fn sidebar_edge_snaps_to_the_rail_and_back() {
    let mut app = two_agent_app();
    point(&mut app, 120, MouseEventKind::Down, 29);
    point(&mut app, 120, MouseEventKind::Drag, 44);
    point(&mut app, 120, MouseEventKind::Drag, 12);
    assert!(!app.wide_sidebar);
    assert!(point(&mut app, 120, MouseEventKind::Up, 12).is_empty());
    assert_eq!(app.sidebar_width, SIDEBAR_WIDTH);

    point(&mut app, 120, MouseEventKind::Down, RAIL_WIDTH - 1);
    point(&mut app, 120, MouseEventKind::Drag, 49);
    assert!(app.wide_sidebar);
    let actions = point(&mut app, 120, MouseEventKind::Up, 49);
    assert_eq!(actions, vec![Action::SaveSidebarWidth(50)]);
}

#[test]
fn sidebar_edge_press_alone_saves_nothing() {
    let mut app = two_agent_app();
    // Drawn narrower than it was set: a click keeps the setting.
    app.sidebar_width = 60;
    point(&mut app, 80, MouseEventKind::Down, 39);
    assert!(app.sidebar_resize.is_some());
    assert!(point(&mut app, 80, MouseEventKind::Up, 39).is_empty());
    assert_eq!(app.sidebar_width, 60);

    // A fresh app, so this press is not the second of a double click.
    let mut app = two_agent_app();
    app.wide_sidebar = false;
    point(&mut app, 80, MouseEventKind::Down, RAIL_WIDTH - 1);
    assert!(point(&mut app, 80, MouseEventKind::Up, RAIL_WIDTH - 1).is_empty());
    assert!(!app.wide_sidebar);
}

#[test]
fn sidebar_edge_double_click_resets() {
    let mut app = two_agent_app();
    app.sidebar_width = 45;
    point(&mut app, 120, MouseEventKind::Down, 44);
    point(&mut app, 120, MouseEventKind::Up, 44);
    let actions = point(&mut app, 120, MouseEventKind::Down, 44);
    assert_eq!(actions, vec![Action::SaveSidebarWidth(SIDEBAR_WIDTH)]);
    assert_eq!(app.sidebar_width, SIDEBAR_WIDTH);
    assert!(app.sidebar_resize.is_none());

    // On the rail it opens the sidebar; nothing changed, so no save.
    app.wide_sidebar = false;
    point(&mut app, 120, MouseEventKind::Down, RAIL_WIDTH - 1);
    point(&mut app, 120, MouseEventKind::Up, RAIL_WIDTH - 1);
    assert!(point(&mut app, 120, MouseEventKind::Down, RAIL_WIDTH - 1).is_empty());
    assert!(app.wide_sidebar);
    assert!(app.sidebar_resize.is_none());
}

#[test]
fn sidebar_edge_slow_clicks_do_not_reset() {
    let mut app = two_agent_app();
    app.sidebar_width = 45;
    let first = Instant::now();
    app.press_sidebar_edge(80, first);
    point(&mut app, 120, MouseEventKind::Up, 44);
    app.press_sidebar_edge(80, first + std::time::Duration::from_millis(500));
    assert_eq!(app.sidebar_width, 45);
    assert!(app.sidebar_resize.is_some());

    // A drag in between is not a double click, however quick.
    point(&mut app, 120, MouseEventKind::Drag, 49);
    point(&mut app, 120, MouseEventKind::Up, 49);
    assert!(point(&mut app, 120, MouseEventKind::Down, 49).is_empty());
    assert_eq!(app.sidebar_width, 50);
}

#[test]
fn sidebar_edge_is_accented_while_dragged() {
    let mut app = two_agent_app();
    let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
    let mut color = |app: &App, column: u16| {
        term.draw(|f| draw(f, app)).unwrap();
        term.backend().buffer()[(column, 5)].fg
    };
    for (wide, column) in [(true, 29), (false, RAIL_WIDTH - 1)] {
        app.wide_sidebar = wide;
        assert_eq!(color(&app, column), app.theme().border);
        app.press_sidebar_edge(80, Instant::now());
        assert_eq!(color(&app, column), app.theme().accent);
        // The drag keeps the next press from being a double click.
        point(&mut app, 120, MouseEventKind::Drag, column);
        point(&mut app, 120, MouseEventKind::Up, column);
    }
}

#[test]
fn sidebar_edge_is_inert_when_narrow() {
    let mut app = two_agent_app();
    let edge = hit(&app, Rect::new(0, 0, 69, 20), RAIL_WIDTH - 1, 5);
    assert!(!matches!(edge, Some(Target::SidebarEdge { .. })));
    point(&mut app, 69, MouseEventKind::Down, RAIL_WIDTH - 1);
    assert!(app.sidebar_resize.is_none());
}

#[test]
fn divider_hit_and_drag_resize_the_split() {
    let mut app = two_agent_app();
    app.open_split_pick(Dir::Right);
    app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let screen = Rect::new(0, 0, 120, 20);
    let main = layout(screen, app.sidebar_cols(), app.show_bar()).main;
    let d = divider_areas(&app, main)[0];
    let ev = |kind, column| ratatui::crossterm::event::MouseEvent {
        kind,
        column,
        row: d.rect.y + 2,
        modifiers: KeyModifiers::NONE,
    };
    use ratatui::crossterm::event::{MouseButton, MouseEventKind};
    let down = ev(MouseEventKind::Down(MouseButton::Left), d.rect.x);
    let target = hit(&app, screen, down.column, down.row);
    assert!(matches!(target, Some(Target::Divider { .. })));
    app.on_mouse(down, target);
    let to = d.area.x + d.area.width * 3 / 4;
    app.on_mouse(ev(MouseEventKind::Drag(MouseButton::Left), to), None);
    let left = app.splits.as_ref().unwrap().areas(main)[0].1.width;
    assert!(left > d.area.width / 2 + 10, "left tile is {left} wide");
    app.on_mouse(ev(MouseEventKind::Up(MouseButton::Left), to), None);
    let after = app.splits.as_ref().unwrap().areas(main)[0].1.width;
    app.on_mouse(
        ev(MouseEventKind::Drag(MouseButton::Left), d.area.x + 5),
        None,
    );
    assert_eq!(app.splits.as_ref().unwrap().areas(main)[0].1.width, after);
}

#[test]
fn click_bar_switches() {
    let mut app = with_bar();
    let screen = Rect::new(0, 0, 120, 20);
    // " 1:main " is 8 wide, then a gap, then " 2:two ".
    assert_eq!(
        hit(&app, screen, 2, 0),
        Some(Target::Workspace(WorkspaceId(1)))
    );
    assert_eq!(
        hit(&app, screen, 10, 0),
        Some(Target::Workspace(WorkspaceId(2)))
    );
    assert_eq!(hit(&app, screen, 100, 0), None);
    // Below the bar and the sidebar title, entries start on row 2.
    assert_eq!(hit(&app, screen, 3, 1), None);
    assert_eq!(hit(&app, screen, 3, 2), Some(Target::Sidebar(PaneId(1))));
    let target = hit(&app, screen, 10, 0);
    let ev = ratatui::crossterm::event::MouseEvent {
        kind: ratatui::crossterm::event::MouseEventKind::Down(
            ratatui::crossterm::event::MouseButton::Left,
        ),
        column: 10,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    app.on_mouse(ev, target);
    assert_eq!(app.current, WorkspaceId(2));
}

#[test]
fn hit_finds_sidebar_headers_and_terminals() {
    let mut app = many(2);
    app.splits
        .as_mut()
        .unwrap()
        .split(PaneId(1), crate::split::Dir::Right, PaneId(2));
    let screen = Rect::new(0, 0, 120, 20);
    // Sidebar: 30 wide, title on row 0, entries on rows 1-2 and 4-5.
    assert_eq!(hit(&app, screen, 3, 0), None);
    assert_eq!(hit(&app, screen, 3, 1), Some(Target::Sidebar(PaneId(1))));
    assert_eq!(hit(&app, screen, 3, 2), Some(Target::Sidebar(PaneId(1))));
    assert_eq!(hit(&app, screen, 3, 3), None);
    assert_eq!(hit(&app, screen, 3, 4), Some(Target::Sidebar(PaneId(2))));
    assert_eq!(hit(&app, screen, 3, 6), None);
    // Main is x 30..120: tiles of 45 columns.
    assert_eq!(hit(&app, screen, 31, 0), Some(Target::Header(PaneId(1))));
    assert_eq!(hit(&app, screen, 80, 0), Some(Target::Header(PaneId(2))));
    assert_eq!(
        hit(&app, screen, 80, 4),
        Some(Target::Term {
            pane: PaneId(2),
            col: 5,
            row: 3
        })
    );
    // The status line is nothing.
    assert_eq!(hit(&app, screen, 50, 19), None);
}

#[test]
fn workspace_drag_marks_the_drop_entry() {
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let left = MouseButton::Left;
    let screen = Rect::new(0, 0, 120, 20);
    let send = |app: &mut App, kind, column| {
        let ev = MouseEvent {
            kind,
            column,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        let target = hit(app, screen, column, 0);
        app.on_mouse(ev, target)
    };
    let marks = |app: &App| {
        let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        let buf = term.backend().buffer();
        (0..buf.area.width)
            .filter_map(|x| {
                let symbol = buf[(x, 0)].symbol();
                (symbol == "◂" || symbol == "▸").then(|| (symbol.to_owned(), x))
            })
            .collect::<Vec<_>>()
    };
    let mut app = with_bar();
    app.on_server(octo_protocol::ServerMsg::WorkspaceAdded(
        octo_protocol::WorkspaceInfo {
            id: WorkspaceId(3),
            name: "three".into(),
            cwd: None,
            order: 3,
        },
    ));
    let entries = bar_entries(&app, layout(screen, Some(SIDEBAR_WIDTH), true).bar.unwrap());
    let (first, last) = (entries[0].1, entries[2].1);

    for (from, to, mark) in [(first, last, "▸"), (last, first, "◂")] {
        send(&mut app, MouseEventKind::Down(left), from.x);
        assert_eq!(marks(&app), []);
        send(&mut app, MouseEventKind::Drag(left), to.x);
        assert_eq!(marks(&app), [(mark.to_owned(), to.right() - 1)]);
        let actions = send(&mut app, MouseEventKind::Up(left), to.x);
        assert_eq!(actions.len(), 1);
        assert_eq!(marks(&app), []);
    }
}

#[test]
fn sidebar_drag_marks_the_drop_row() {
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let left = MouseButton::Left;
    let screen = Rect::new(0, 0, 120, 20);
    let send = |app: &mut App, kind, column, row| {
        let ev = MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        let target = hit(app, screen, column, row);
        app.on_mouse(ev, target)
    };
    let marks = |app: &App| {
        let mut term = Terminal::new(TestBackend::new(120, 20)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        let buf = term.backend().buffer();
        let mut found = Vec::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                let symbol = buf[(x, y)].symbol();
                if symbol == "▲" || symbol == "▼" {
                    found.push((symbol.to_owned(), x, y));
                }
            }
        }
        found
    };

    for wide in [true, false] {
        let mut app = many(3);
        app.wide_sidebar = wide;
        let areas = layout(screen, app.sidebar_cols(), app.show_bar());
        let area = areas.sidebar.or(areas.rail).unwrap();
        let inner = sidebar_block().inner(area);
        let rows: Vec<u16> = (inner.y..inner.bottom())
            .filter(|&y| hit(&app, screen, inner.x, y).is_some())
            .collect();
        let row_of = |app: &App, id| {
            *rows
                .iter()
                .find(|&&y| hit(app, screen, inner.x, y) == Some(Target::Sidebar(PaneId(id))))
                .unwrap()
        };
        let (first, last) = (row_of(&app, 1), row_of(&app, 3));
        let x = inner.right() - 1;

        for (from, to, mark) in [(first, last, "▼"), (last, first, "▲")] {
            send(&mut app, MouseEventKind::Down(left), inner.x, from);
            assert_eq!(marks(&app), []);
            send(&mut app, MouseEventKind::Drag(left), inner.x, to);
            assert_eq!(marks(&app), [(mark.to_owned(), x, to)]);
            let actions = send(&mut app, MouseEventKind::Up(left), inner.x, to);
            assert_eq!(actions.len(), 1);
            assert_eq!(marks(&app), []);
        }
    }
}

#[test]
fn hit_sidebar_rows_follow_the_three_densities() {
    let app = many(5);
    let row = |id| Some(Target::Sidebar(PaneId(id)));
    // Title, entries, status line. Five two-line entries need 14 rows with
    // gaps and 10 without.
    let gaps = Rect::new(0, 0, 120, 16);
    assert_eq!(hit(&app, gaps, 3, 2), row(1));
    assert_eq!(hit(&app, gaps, 3, 3), None);
    assert_eq!(hit(&app, gaps, 3, 14), row(5));
    let tight = Rect::new(0, 0, 120, 15);
    assert_eq!(hit(&app, tight, 3, 3), row(2));
    assert_eq!(hit(&app, tight, 3, 10), row(5));
    assert_eq!(hit(&app, tight, 3, 11), None);
    let short = Rect::new(0, 0, 120, 11);
    for y in 1..=5 {
        assert_eq!(hit(&app, short, 3, y), row(u32::from(y)));
    }
    assert_eq!(hit(&app, short, 3, 6), None);
}

#[test]
fn hit_sidebar_rows_follow_attention_order() {
    let mut app = many(3);
    app.panes[2].info.state = octo_protocol::AgentState::Waiting;
    app.sidebar_order = SidebarOrder::Attention;
    app.tick();
    let screen = Rect::new(0, 0, 120, 20);
    assert_eq!(hit(&app, screen, 3, 2), Some(Target::Sidebar(PaneId(3))));
    assert_eq!(hit(&app, screen, 3, 6), Some(Target::Sidebar(PaneId(1))));
    // The focused agent's second line.
    assert_eq!(hit(&app, screen, 3, 7), Some(Target::Sidebar(PaneId(1))));
    assert_eq!(hit(&app, screen, 3, 8), Some(Target::Sidebar(PaneId(2))));
    assert!(render(&app).contains("NEEDS YOU"));
}

#[test]
fn sidebar_click_on_a_subagent_tree_selects_the_parent() {
    let app = with_subagents();
    let screen = Rect::new(0, 0, 110, 24);
    let inner = sidebar_block().inner(
        layout(screen, app.sidebar_cols(), app.show_bar())
            .sidebar
            .unwrap(),
    );
    let (_, tree) = sidebar_rows(&app, inner)
        .into_iter()
        .find(|r| r.0 == SidebarRow::Subagents(PaneId(3)))
        .expect("a tree row");
    assert_eq!(tree.height, 2);
    for y in tree.y..tree.bottom() {
        assert_eq!(
            hit(&app, screen, tree.x + 2, y),
            Some(Target::Sidebar(PaneId(3)))
        );
    }
}

#[test]
fn click_on_a_sidebar_heading_does_nothing() {
    let app = grouped();
    let screen = Rect::new(0, 0, 120, 20);
    // The title takes the first row.
    assert_eq!(hit(&app, screen, 3, 1), None);
    assert_eq!(hit(&app, screen, 3, 2), Some(Target::Sidebar(PaneId(2))));
}
