use super::*;

fn web_status(reply: bool, devices: Vec<octo_protocol::WebDevice>) -> ServerMsg {
    ServerMsg::Web(WebStatus {
        enabled: true,
        reply,
        devices,
        ..Default::default()
    })
}

fn device(id: &str) -> octo_protocol::WebDevice {
    octo_protocol::WebDevice {
        id: id.into(),
        name: "Android · Chrome".into(),
        created_ms: 0,
        last_seen_ms: 0,
        reply: false,
    }
}

#[test]
fn phone_view_opens_toggles_and_closes() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.on_key(prefix());
    assert!(a.on_key(press(KeyCode::Char('W'))).is_empty());
    assert_eq!(a.mode, Mode::PhoneView);

    let send = |m| Action::Send(m);
    let pair = |reply| send(ClientMsg::WebPair { reply });
    assert_eq!(
        a.on_key(press(KeyCode::Char('t'))),
        vec![send(ClientMsg::SetWeb { enabled: true }), pair(false)]
    );
    a.on_server(web_status(false, Vec::new()));
    assert_eq!(
        a.on_key(press(KeyCode::Char('t'))),
        vec![send(ClientMsg::SetWeb { enabled: false })]
    );
    assert_eq!(a.mode, Mode::PhoneView);

    for close in [KeyCode::Esc, KeyCode::Char('q')] {
        a.mode = Mode::PhoneView;
        assert_eq!(a.on_key(press(close)), vec![send(ClientMsg::WebCancelPair)]);
        assert_eq!(a.mode, Mode::Normal);
    }
}

#[test]
fn phone_pairing_keys() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    let pair = |reply| vec![Action::Send(ClientMsg::WebPair { reply })];
    a.on_server(web_status(false, Vec::new()));
    a.on_key(prefix());
    assert_eq!(a.on_key(press(KeyCode::Char('W'))), pair(false));
    assert_eq!(a.on_key(press(KeyCode::Char('n'))), pair(false));
    // replies are off in config: `r` does nothing
    assert!(a.on_key(press(KeyCode::Char('r'))).is_empty());
    assert!(!a.pair_reply);
    a.on_server(web_status(true, Vec::new()));
    assert_eq!(a.on_key(press(KeyCode::Char('r'))), pair(true));
    assert!(a.pair_reply);
    assert_eq!(a.on_key(press(KeyCode::Char('n'))), pair(true));
    assert!(a.on_key(press(KeyCode::Char('d'))).is_empty());
    assert_eq!(a.mode, Mode::PhoneDevices { selected: 0 });
}

#[test]
fn phone_devices_move_and_revoke() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.on_server(web_status(false, vec![device("aa"), device("bb")]));
    a.mode = Mode::PhoneDevices { selected: 0 };
    a.on_key(press(KeyCode::Char('j')));
    assert_eq!(a.mode, Mode::PhoneDevices { selected: 1 });
    a.on_key(press(KeyCode::Down));
    assert_eq!(a.mode, Mode::PhoneDevices { selected: 1 });
    a.on_key(press(KeyCode::Char('k')));
    assert_eq!(a.mode, Mode::PhoneDevices { selected: 0 });
    a.on_key(press(KeyCode::Down));
    assert_eq!(
        a.on_key(press(KeyCode::Char('x'))),
        vec![Action::Send(ClientMsg::WebRevoke {
            id: Some("bb".into())
        })]
    );
    assert_eq!(
        a.on_key(press(KeyCode::Char('X'))),
        vec![Action::Send(ClientMsg::WebRevoke { id: None })]
    );
    assert!(a.on_key(press(KeyCode::Esc)).is_empty());
    assert_eq!(a.mode, Mode::PhoneView);
}
