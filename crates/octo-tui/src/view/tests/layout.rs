use super::*;

#[test]
fn split_draws_a_divider_and_marks_the_visible_agent() {
    let mut app = two_agent_app();
    assert!(divider_areas(&app, Rect::new(0, 0, 90, 8)).is_empty());
    assert!(!render(&app).contains('▎'));
    app.open_split_pick(Dir::Right);
    app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(divider_areas(&app, Rect::new(0, 0, 90, 8)).len(), 1);
    let text = render(&app);
    // The sidebar's border is a `│` too, so look for the focus mark.
    assert!(text.contains('▐'));
    assert!(text.contains('▎'));
}

/// The divider cells of `app` drawn on a 110x11 screen, top to bottom.
fn divider_column(app: &App) -> Vec<(String, Color)> {
    let mut term = Terminal::new(TestBackend::new(110, 11)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    let main = layout(term.backend().buffer().area, Some(SIDEBAR_WIDTH), false).main;
    let d = divider_areas(app, main)[0].rect;
    d.rows()
        .map(|r| {
            let cell = &term.backend().buffer()[(r.x, r.y)];
            (cell.symbol().to_owned(), cell.fg)
        })
        .collect()
}

#[test]
fn divider_marks_the_side_of_the_focused_tile() {
    let mut app = many(2);
    app.splits
        .as_mut()
        .unwrap()
        .split(PaneId(1), Dir::Right, PaneId(2));
    let accent = app.theme().accent;
    let all = |app: &App, symbol: &str| {
        divider_column(app)
            .iter()
            .all(|(s, fg)| s == symbol && *fg == accent)
    };
    assert!(all(&app, "▌"));
    app.show(PaneId(2));
    assert!(all(&app, "▐"));
}

#[test]
fn divider_marks_only_the_rows_of_a_stacked_focused_tile() {
    let mut app = many(3);
    let tree = app.splits.as_mut().unwrap();
    tree.split(PaneId(1), Dir::Right, PaneId(2));
    tree.split(PaneId(2), Dir::Down, PaneId(3));
    app.show(PaneId(3));
    let plain = ("│".to_owned(), app.theme().border);
    let marked = ("▐".to_owned(), app.theme().accent);
    let column = divider_column(&app);
    let first = column.iter().position(|c| *c == marked).unwrap();
    assert!(first > 0);
    assert!(column[..first].iter().all(|c| *c == plain));
    assert!(column[first..].iter().all(|c| *c == marked));
}
