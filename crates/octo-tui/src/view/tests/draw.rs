use super::*;

#[test]
fn pr_status_is_marked_without_relying_on_color() {
    let mut app = worktree_app(AgentState::Idle, 12);
    app.panes[0].info.pr = pull_request(7);
    // Short enough for the longest label to fit beside it.
    app.panes[0].info.name = "cc".into();
    for (status, label) in [
        (None, "#7 "),
        (pr_status(PrState::Open, PrChecks::None, false), "#7 "),
        (pr_status(PrState::Open, PrChecks::Pending, false), "#7…"),
        (pr_status(PrState::Open, PrChecks::Passing, false), "#7✓"),
        (pr_status(PrState::Open, PrChecks::Failing, true), "#7✗"),
        (pr_status(PrState::Open, PrChecks::Passing, true), "#7±"),
        (
            pr_status(PrState::Merged, PrChecks::Passing, false),
            "#7 merged",
        ),
        (
            pr_status(PrState::Closed, PrChecks::Failing, false),
            "#7 closed",
        ),
    ] {
        app.panes[0].info.pr_status = status;
        let side = render(&app);
        assert!(side.contains(label), "{label}: {side}");
        app.mode = Mode::Overview { selected: 0 };
        let card = screen(&app, 100, 24);
        assert!(card.contains(label), "{label}: {card}");
        app.mode = Mode::Normal;
    }
}

#[test]
fn fade_skips_the_theme_picker_and_status_line() {
    let mut app = two_agent_app();
    let muted = app.theme().muted;
    let before = buffer(&app);
    command(&mut app, 't');
    let after = buffer(&app);
    for x in 0..30 {
        assert_eq!(after[(x, 0)], before[(x, 0)]);
    }

    press(&mut app, KeyCode::Esc);
    command(&mut app, 'q');
    let after = buffer(&app);
    assert!((0..110).any(|x| after[(x, 23)].fg != muted));
}

#[test]
fn draws_two_tiles_side_by_side() {
    let mut app = many(2);
    app.splits
        .as_mut()
        .unwrap()
        .split(PaneId(1), crate::split::Dir::Right, PaneId(2));
    let main = Rect::new(0, 0, 80, 20);
    let tiles = tile_areas(&app, main);
    assert_eq!(tiles.len(), 2);
    // One column between the tiles is the divider.
    assert_eq!(tiles[0].1, Rect::new(0, 0, 39, 1));
    assert_eq!(tiles[0].2, Rect::new(0, 1, 39, 19));
    assert_eq!(tiles[1].1, Rect::new(40, 0, 40, 1));
    let text = render(&app);
    assert!(text.contains("agent-1"));
    assert!(text.contains("agent-2"));
}

#[test]
fn zoomed_draws_only_focused() {
    let mut app = many(2);
    command(&mut app, 'z');
    let tiles = tile_areas(&app, Rect::new(0, 0, 80, 20));
    assert_eq!(tiles.len(), 1);
    assert_eq!(tiles[0].0, PaneId(1));
    assert_eq!(tiles[0].2, Rect::new(0, 1, 80, 19));
    // The sidebar lists every pane; only the focused one has a header.
    let text = render(&app);
    assert_eq!(text.matches("agent-1").count(), 2);
    assert_eq!(text.matches("agent-2").count(), 1);
}
