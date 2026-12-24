use super::*;

#[test]
fn files_view_moves_and_enter_focuses() {
    let now = octo_protocol::now_ms();
    let touched = |id, path: &str, ago| PaneInfo {
        touched: vec![FileTouch {
            path: path.into(),
            at: now - ago,
        }],
        ..info(id, AgentState::Idle)
    };
    let mut a = app(vec![touched(1, "a", 2000), touched(2, "b", 3000)]);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('F')));
    assert_eq!(a.mode, Mode::Files { selected: 0 });
    a.on_key(press(KeyCode::Char('j')));
    a.on_key(press(KeyCode::Down));
    assert_eq!(a.mode, Mode::Files { selected: 1 });
    // "b" moves to the top and stays selected.
    a.on_server(ServerMsg::PaneUpdated(touched(2, "b", 0)));
    assert_eq!(a.mode, Mode::Files { selected: 0 });
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.focused(), Some(PaneId(2)));
    for close in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('F')] {
        a.mode = Mode::Files { selected: 0 };
        a.on_key(press(close));
        assert_eq!(a.mode, Mode::Normal);
    }
}

fn app_back_from(away_ms: u64) -> App {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.away = Some(AwayDigest {
        since: 0,
        away_ms,
        panes: [1, 2]
            .map(|id| octo_protocol::AwayPane {
                id: PaneId(id),
                turns: 1,
                waiting: false,
                exited: false,
                files: Vec::new(),
                files_total: 0,
                pr: None,
            })
            .into(),
    });
    a
}

#[test]
fn away_opens_only_after_the_threshold() {
    let mut a = app_back_from(5 * 60_000 - 1);
    a.open_away_at_startup(5);
    assert_eq!(a.mode, Mode::Normal);
    let mut a = app_back_from(5 * 60_000);
    a.open_away_at_startup(0);
    assert_eq!(a.mode, Mode::Normal);
    a.open_away_at_startup(5);
    assert_eq!(a.mode, Mode::Away { selected: 0 });
}

#[test]
fn away_moves_enter_focuses_and_reopens() {
    let mut a = app_back_from(0);
    a.run_command(Command::Away);
    a.on_key(press(KeyCode::Char('j')));
    a.on_key(press(KeyCode::Down));
    assert_eq!(a.mode, Mode::Away { selected: 1 });
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.focused(), Some(PaneId(2)));
    for close in [KeyCode::Esc, KeyCode::Char('q')] {
        a.run_command(Command::Away);
        a.on_key(press(close));
        assert_eq!(a.mode, Mode::Normal);
    }
    a.away = None;
    a.run_command(Command::Away);
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.flash(), Some("nothing new"));
}
