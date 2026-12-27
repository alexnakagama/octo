use super::*;

/// The overview of one agent in `state`, with `r` pressed on it.
fn replying(state: AgentState, activity: Option<ActivityKind>) -> App {
    let mut i = info(1, state);
    i.command = vec!["claude".into()];
    i.activity = activity.map(|kind| Activity {
        kind,
        text: "run rm".into(),
    });
    let mut a = app(vec![i]);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('o')));
    a.on_key(press(KeyCode::Char('r')));
    a
}

fn reply_kind(a: &App) -> Option<ReplyKind> {
    a.reply.as_ref().map(|r| r.kind)
}

#[test]
fn reply_opens_edits_and_cancels() {
    let mut a = replying(AgentState::Waiting, Some(ActivityKind::TurnDone));
    assert_eq!(reply_kind(&a), Some(ReplyKind::Text));
    type_text(&mut a, "qoj");
    a.on_key(press(KeyCode::Backspace));
    a.on_paste("a\r\nb".into());
    assert_eq!(a.input, "qoa b");
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.reply, None);
    assert_eq!(a.mode, Mode::Overview { selected: 0 });

    let mut a = replying(AgentState::Waiting, Some(ActivityKind::Permission));
    assert_eq!(reply_kind(&a), Some(ReplyKind::Keys));
    a.on_paste("yes".into());
    type_text(&mut a, "x");
    assert!(a.input.is_empty());
}

#[test]
fn reply_to_a_working_agent_is_queued() {
    let mut a = replying(AgentState::Working, None);
    assert_eq!(reply_kind(&a), Some(ReplyKind::Queue));
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    type_text(&mut a, "go");
    a.on_paste(" on\n".into());
    // The turn ending meanwhile doesn't hold it back.
    a.panes[0].info.state_since += 1;
    let actions = a.on_key(press(KeyCode::Enter));
    let queue = ClientMsg::Queue {
        pane: PaneId(1),
        text: "go on ".into(),
    };
    assert_eq!(actions, vec![Action::Send(queue)]);
    assert_eq!(a.reply, None);
    assert_eq!(a.flash(), Some("queued for p1"));
}

#[test]
fn reply_box_and_clearing_come_from_the_queue_commands() {
    let mut i = info(1, AgentState::Idle);
    i.command = vec!["claude".into()];
    let mut a = app(vec![i]);
    let offered = |a: &App| {
        a.palette_lines()
            .contains(&PaletteLine::Row(PaletteRow::Command(Command::ClearQueue)))
    };
    assert!(!offered(&a));
    a.on_key(prefix());
    assert!(a.on_key(press(KeyCode::Char('E'))).is_empty());
    assert_eq!(a.flash(), Some("nothing is queued"));

    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('e')));
    assert_eq!(a.mode, Mode::Overview { selected: 0 });
    assert_eq!(reply_kind(&a), Some(ReplyKind::Queue));
    a.on_key(press(KeyCode::Esc));
    a.on_key(press(KeyCode::Esc));

    a.panes[0].info.queued = vec!["next".into()];
    assert!(offered(&a));
    a.on_key(prefix());
    let clear = ClientMsg::ClearQueue { pane: PaneId(1) };
    assert_eq!(
        a.on_key(press(KeyCode::Char('E'))),
        vec![Action::Send(clear)]
    );

    a.panes[0].info.command = vec!["/bin/zsh".into()];
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('e')));
    assert_eq!(a.reply, None);
    assert_eq!(a.flash(), Some("can't queue: it is a shell"));
}

#[test]
fn reply_is_refused_where_it_cannot_be_given() {
    let a = replying(AgentState::Exited { code: Some(0) }, None);
    assert_eq!(a.reply, None);
    assert!(a.flash().is_some_and(|f| f.starts_with("can't reply")));
    let mut a = replying(AgentState::Waiting, Some(ActivityKind::Permission));
    a.on_key(press(KeyCode::Esc));
    a.overview_cols = 0;
    a.on_key(press(KeyCode::Char('r')));
    assert_eq!(a.reply, None);

    a.panes[0].info.command = vec!["/bin/zsh".into()];
    // Listed for what an agent started in it by hand reports.
    a.panes[0].info.activity = Some(octo_protocol::Activity {
        kind: ActivityKind::TurnDone,
        text: String::new(),
    });
    a.on_key(press(KeyCode::Char('r')));
    assert_eq!(a.flash(), Some("can't reply: it is a shell"));
}

#[test]
fn reply_holds_the_mouse_and_goes_with_its_pane() {
    let mut a = replying(AgentState::Idle, None);
    let click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    a.on_mouse(click, Some(Target::OverviewOutside));
    assert_eq!(a.mode, Mode::Overview { selected: 0 });
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert_eq!(a.reply, None);
    assert_eq!(a.flash(), Some("p1 is gone, reply dropped"));
}

fn input_to(pane: u32, data: &[u8]) -> Action {
    Action::Send(ClientMsg::Input {
        pane: PaneId(pane),
        data: data.to_vec(),
    })
}

fn update_first(a: &mut App, change: impl FnOnce(&mut PaneInfo)) {
    let mut info = a.panes[0].info.clone();
    change(&mut info);
    a.on_server(ServerMsg::PaneUpdated(info));
}

#[test]
fn reply_keys_are_sent_as_they_are() {
    for (key, data) in [('1', b"1"), ('2', b"2"), ('3', b"3"), ('d', b"\x1b")] {
        let mut a = replying(AgentState::Waiting, Some(ActivityKind::Permission));
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert!(a.on_key(press(KeyCode::Char('4'))).is_empty());
        assert_eq!(a.on_key(press(KeyCode::Char(key))), vec![input_to(1, data)]);
        assert_eq!(a.reply, None);
    }
}

#[test]
fn reply_to_a_stale_prompt_sends_nothing() {
    let changes: [fn(&mut PaneInfo); 3] = [
        |i| i.state = AgentState::Idle,
        |i| i.state_since += 1,
        |i| i.activity = None,
    ];
    for change in changes {
        let mut a = replying(AgentState::Waiting, Some(ActivityKind::Permission));
        update_first(&mut a, change);
        assert!(a.on_key(press(KeyCode::Char('1'))).is_empty());
        assert_eq!(a.reply, None);
        assert_eq!(a.flash(), Some("p1 has moved on, check again"));
    }
}

#[test]
fn reply_to_a_stale_text_sends_on_the_second_enter() {
    let mut a = replying(AgentState::Idle, None);
    a.on_server(ServerMsg::Snapshot {
        pane: PaneId(1),
        seq: 0,
        size: Size { rows: 3, cols: 40 },
        data: b"\x1b[?2004h".to_vec(),
    });
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    type_text(&mut a, "go");
    update_first(&mut a, |i| i.state_since += 1);
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    assert_eq!(a.input, "go");
    assert_eq!(a.flash(), Some("p1 has moved on, check again"));
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        vec![input_to(1, b"\x1b[200~go\x1b[201~")]
    );
    assert_eq!(a.reply, None);
    std::thread::sleep(ENTER_DELAY);
    a.tick();
    assert_eq!(a.take_actions(), vec![input_to(1, b"\r")]);
}

#[test]
fn reply_moves_on_to_the_next_waiting_agent() {
    let waiting = |id, since| {
        let mut i = info(id, AgentState::Waiting);
        i.command = vec!["claude".into()];
        i.state_since = since;
        i.activity = Some(Activity {
            kind: ActivityKind::Permission,
            text: String::new(),
        });
        i
    };
    let mut a = app(vec![
        waiting(1, 100),
        waiting(2, 200),
        info(3, AgentState::Idle),
    ]);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('o')));
    a.on_key(press(KeyCode::Left));
    a.on_key(press(KeyCode::Char('r')));
    a.on_key(press(KeyCode::Char('1')));
    assert_eq!(a.mode, Mode::Overview { selected: 1 });
    update_first(&mut a, |i| i.state = AgentState::Idle);
    let selected = a.overview_order()[0];
    assert_eq!(selected, PaneId(2));
    assert_eq!(a.mode, Mode::Overview { selected: 0 });
    // Nobody else is waiting: the selection stays.
    a.on_key(press(KeyCode::Char('r')));
    a.on_key(press(KeyCode::Char('1')));
    assert_eq!(a.mode, Mode::Overview { selected: 0 });
}
