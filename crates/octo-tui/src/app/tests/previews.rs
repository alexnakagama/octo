use super::*;

#[test]
fn help_opens_scrolls_and_closes() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    let open = |a: &mut App| {
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('?')));
        assert_eq!(a.mode, Mode::Help { scroll: 0 });
    };
    open(&mut a);
    a.help_bounds = (20, 8);
    let at = |a: &mut App, code| {
        assert!(
            a.on_key(press(code)).is_empty(),
            "nothing reaches the agent"
        );
        match a.mode {
            Mode::Help { scroll } => scroll,
            mode => panic!("left help: {mode:?}"),
        }
    };
    assert_eq!(at(&mut a, KeyCode::Char('k')), 0);
    assert_eq!(at(&mut a, KeyCode::Char('j')), 1);
    assert_eq!(at(&mut a, KeyCode::PageDown), 9);
    assert_eq!(at(&mut a, KeyCode::Char('G')), 20);
    assert_eq!(at(&mut a, KeyCode::Char('j')), 20);
    assert_eq!(at(&mut a, KeyCode::Char('k')), 19);
    assert_eq!(at(&mut a, KeyCode::Char('g')), 0);
    for close in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('?')] {
        a.on_key(press(close));
        assert_eq!(a.mode, Mode::Normal);
        open(&mut a);
    }
}

#[test]
fn help_takes_the_mouse() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.mode = Mode::Help { scroll: 0 };
    a.help_bounds = (20, 8);
    let mouse = |a: &mut App, kind, target| {
        let ev = MouseEvent {
            kind,
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        assert!(a.on_mouse(ev, target).is_empty());
        a.mode
    };
    assert_eq!(
        mouse(&mut a, MouseEventKind::ScrollDown, None),
        Mode::Help { scroll: 3 }
    );
    assert_eq!(
        mouse(&mut a, MouseEventKind::ScrollUp, None),
        Mode::Help { scroll: 0 }
    );
    let click = MouseEventKind::Down(MouseButton::Left);
    assert_eq!(mouse(&mut a, click, None), Mode::Help { scroll: 0 });
    assert_eq!(
        mouse(&mut a, click, Some(Target::HelpOutside)),
        Mode::Normal
    );
}

fn caught_up(pane: u32, message: &str) -> ServerMsg {
    ServerMsg::CatchUp {
        pane: PaneId(pane),
        catch_up: CatchUp {
            prompt: Some("fix it".into()),
            message: Some(message.into()),
            ..CatchUp::default()
        },
    }
}

#[test]
fn catch_up_is_asked_for_shown_and_closed() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.on_key(prefix());
    assert_eq!(
        a.on_key(press(KeyCode::Char('b'))),
        vec![Action::Send(ClientMsg::CatchUp { pane: PaneId(1) })]
    );
    for close in [KeyCode::Esc, KeyCode::Enter, KeyCode::Char('q')] {
        a.on_server(caught_up(1, "done"));
        assert_eq!(a.mode, Mode::CatchUp);
        assert!(a.on_paste("typed".into()).is_empty());
        assert!(a.on_key(press(close)).is_empty());
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.catch_up.is_none());
    }
}

#[test]
fn catch_up_reply_is_dropped_after_moving_on() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.on_server(caught_up(2, "done"));
    assert_eq!(a.mode, Mode::Normal);
    a.on_key(prefix());
    a.on_server(caught_up(1, "done"));
    assert!(a.catch_up.is_none());
}

#[test]
fn catch_up_scrolls_within_the_text_and_closes_with_its_pane() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.preview_size = (80, 5);
    a.on_server(caught_up(1, &"line\n".repeat(20)));
    let scroll = |a: &App| a.catch_up.as_ref().unwrap().scroll;
    a.on_key(press(KeyCode::Char('k')));
    assert_eq!(scroll(&a), 0);
    a.on_key(press(KeyCode::Char('G')));
    let last = scroll(&a);
    assert!(last > 0);
    a.on_key(press(KeyCode::Char('j')));
    assert_eq!(scroll(&a), last);
    a.on_key(press(KeyCode::Char('g')));
    assert_eq!(scroll(&a), 0);
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.catch_up.is_none());
}
