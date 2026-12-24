use super::*;

#[test]
fn scroll_keys_move_the_view_without_sending_input() {
    let mut a = scrolling();
    for (code, expected) in [
        (KeyCode::PageUp, 3),
        (KeyCode::Up, 4),
        (KeyCode::Char('k'), 5),
        (KeyCode::Down, 4),
        (KeyCode::Char('j'), 3),
        (KeyCode::PageDown, 0),
        (KeyCode::Char('g'), 7),
        (KeyCode::Char('G'), 0),
        (KeyCode::Char('x'), 0),
        (KeyCode::Enter, 0),
    ] {
        assert!(a.on_key(press(code)).is_empty(), "{code:?}");
        assert_eq!(offset(&a), expected, "{code:?}");
    }
    assert!(a.on_paste("text".into()).is_empty());
    assert!(a.on_key(prefix()).is_empty());
    assert_eq!(a.mode, Mode::Scroll);
}

fn type_search(a: &mut App, text: &str) {
    a.on_key(press(KeyCode::Char('/')));
    for c in text.chars() {
        assert!(a.on_key(press(KeyCode::Char(c))).is_empty());
    }
}

/// The current match and the count.
type Found = (Option<(u16, u16)>, Option<(usize, usize)>);

fn found(a: &App) -> Found {
    let search = a.search.as_ref().unwrap();
    (search.current, search.count)
}

#[test]
fn search_jumps_to_the_nearest_match_as_you_type() {
    let mut a = scrolling();
    a.on_scroll(2);
    type_search(&mut a, "");
    assert_eq!(found(&a), (None, None));

    // Above the view: centered.
    a.on_key(press(KeyCode::Char('2')));
    assert_eq!(offset(&a), 7);
    assert_eq!(found(&a), (Some((1, 0)), Some((1, 1))));

    // No match returns to where the search started.
    a.on_key(press(KeyCode::Char('x')));
    assert_eq!(offset(&a), 2);
    assert_eq!(found(&a), (None, Some((0, 0))));

    // A visible match doesn't move the view.
    a.on_key(press(KeyCode::Backspace));
    a.on_key(press(KeyCode::Backspace));
    a.on_key(press(KeyCode::Char('7')));
    assert_eq!(offset(&a), 2);
    assert_eq!(found(&a), (Some((1, 0)), Some((1, 1))));
}

#[test]
fn search_wraps_around_to_the_newest_match() {
    let mut a = scrolling();
    a.on_scroll(7);
    type_search(&mut a, "10");
    assert_eq!(offset(&a), 0);
    assert_eq!(found(&a), (Some((2, 0)), Some((1, 1))));
}

#[test]
fn search_enter_keeps_it_and_esc_drops_it() {
    let mut a = scrolling();
    type_search(&mut a, "");
    a.on_key(press(KeyCode::Enter));
    assert!(a.search.is_none());

    type_search(&mut a, "q");
    a.on_key(press(KeyCode::Enter));
    assert!(!a.search.as_ref().unwrap().typing);
    assert_eq!(a.mode, Mode::Scroll);

    a.on_scroll(1);
    type_search(&mut a, "2");
    assert_eq!(offset(&a), 7);
    a.on_key(press(KeyCode::Esc));
    assert!(a.search.is_none());
    assert_eq!(offset(&a), 1);
    assert_eq!(a.mode, Mode::Scroll);
}

#[test]
fn search_takes_a_paste_as_one_line_and_ends_with_scroll_mode() {
    let mut a = scrolling();
    type_search(&mut a, "");
    assert!(a.on_paste("a\r\nb\t".into()).is_empty());
    assert_eq!(a.search.as_ref().unwrap().text, "a b");
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.search.is_none());
}

#[test]
fn search_n_goes_older_and_shift_n_newer_wrapping() {
    let mut a = scrolling();
    // "1" is on the oldest line and on the newest, "10".
    type_search(&mut a, "1");
    a.on_key(press(KeyCode::Enter));
    assert_eq!(found(&a), (Some((2, 0)), Some((1, 2))));
    for (key, expected, current, count) in [
        ('n', 7, (0, 0), (2, 2)),
        ('n', 0, (2, 0), (1, 2)),
        ('N', 7, (0, 0), (2, 2)),
        ('N', 0, (2, 0), (1, 2)),
    ] {
        a.on_key(press(KeyCode::Char(key)));
        assert_eq!(offset(&a), expected, "{key}");
        assert_eq!(found(&a), (Some(current), Some(count)), "{key}");
    }
}

#[test]
fn search_forgets_the_match_when_the_view_moves() {
    let mut a = scrolling();
    type_search(&mut a, "1");
    a.on_key(press(KeyCode::Enter));
    for code in [KeyCode::Up, KeyCode::PageUp, KeyCode::Char('g')] {
        a.on_key(press(KeyCode::Char('n')));
        a.on_key(press(code));
        assert_eq!(found(&a), (None, None), "{code:?}");
    }
    // At the oldest line: `n` goes on from the view.
    a.on_key(press(KeyCode::Char('n')));
    assert_eq!(offset(&a), 7);
    assert_eq!(found(&a), (Some((0, 0)), Some((2, 2))));

    a.on_server(ServerMsg::Snapshot {
        pane: PaneId(1),
        seq: 2,
        size: Size { rows: 3, cols: 10 },
        data: b"1".to_vec(),
    });
    assert_eq!(found(&a), (None, None));
    assert!(a.search.as_ref().unwrap().query.is_some());

    // Esc drops the search first, then leaves scroll mode.
    a.on_key(press(KeyCode::Esc));
    assert!(a.search.is_none());
    assert_eq!(a.mode, Mode::Scroll);
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn leaving_scroll_mode_snaps_to_live() {
    for code in [KeyCode::Char('q'), KeyCode::Esc] {
        let mut a = scrolling();
        a.on_scroll(3);
        assert_eq!(offset(&a), 3);
        assert_eq!(a.on_key(press(code)), vec![Action::SetMouseCapture(false)]);
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(offset(&a), 0);
        a.on_scroll(3);
        assert_eq!(offset(&a), 0, "the wheel does nothing outside scroll mode");
    }
}

#[test]
fn removing_the_focused_pane_leaves_scroll_mode() {
    let mut a = scrolling();
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
    assert_eq!(a.mode, Mode::Scroll);
    assert!(a.take_actions().is_empty());

    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.take_actions(), vec![Action::SetMouseCapture(false)]);
}

#[test]
fn focusing_a_spawned_pane_leaves_scroll_mode() {
    let mut a = scrolling();
    a.on_scroll(3);
    a.on_server(ServerMsg::Spawned { pane: PaneId(2) });
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.take_actions(), vec![Action::SetMouseCapture(false)]);
    assert_eq!(a.panes[0].mirror.scroll_offset(), 0);
}

#[test]
fn diff_view_scrolls_within_bounds_and_closes() {
    let mut a = reviewing();
    for (code, expected) in [
        (KeyCode::Up, (0, 0)),
        (KeyCode::Char('j'), (1, 0)),
        (KeyCode::Down, (2, 0)),
        (KeyCode::Char('j'), (3, 1)),
        (KeyCode::Char('k'), (2, 1)),
        (KeyCode::PageDown, (5, 3)),
        (KeyCode::PageUp, (2, 2)),
        (KeyCode::Char('G'), (9, 7)),
        (KeyCode::PageDown, (9, 7)),
        (KeyCode::Char('g'), (0, 0)),
        (KeyCode::Char('z'), (0, 0)),
    ] {
        assert!(a.on_key(press(code)).is_empty(), "{code:?}");
        assert_eq!(
            a.diff.as_ref().map(|d| (d.cursor, d.offset)),
            Some(expected),
            "{code:?}"
        );
    }
    assert!(a.on_paste("text".into()).is_empty());
    a.on_key(press(KeyCode::Char('q')));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.diff, None);
}

#[test]
fn diff_fold_scrolls_by_the_rows_on_show() {
    let lines = TWO_FILES.lines().map(str::to_owned).collect();
    let mut diff = DiffView::new(PaneId(1), lines, false);
    diff.move_to(3, 2);
    diff.set_viewed(vec![true, false], 2);
    // The cursor was in the file that folded.
    assert_eq!((diff.cursor, diff.offset), (0, 0));

    diff.move_to(9, 2);
    assert_eq!((diff.cursor, diff.offset), (9, 3));
    diff.move_by(-1, 2);
    assert_eq!((diff.cursor, diff.offset), (8, 3));
    // The wheel counts rows on show too, and takes the cursor along.
    diff.scroll_to(0, 2);
    assert_eq!((diff.cursor, diff.offset), (6, 0));
    diff.scroll_to(100, 2);
    assert_eq!((diff.cursor, diff.offset), (8, 3));

    diff.set_viewed(vec![false, false], 2);
    assert_eq!(diff.visible.len(), 10);
    // The top row stays on top.
    assert_eq!((diff.cursor, diff.offset), (8, 8));
}
