use super::*;

#[test]
fn phone_view_shows_the_code_only_where_it_fits() {
    let url = "http://192.168.100.200:7878/pair?c=0123456789abcdef0123456789abcdef";
    let pair = |url: &str, alt: Option<&str>| {
        Some(octo_protocol::WebPairCode {
            url: url.into(),
            alt_url: alt.map(Into::into),
            reply: false,
            expires_ms: now_ms() + 3_600_000,
        })
    };
    let mut app = worktree_app(AgentState::Idle, 1);
    app.mode = Mode::PhoneView;
    let off = draw_at(&app, 80, 24);
    assert!(off.contains("phone view: off"), "{off}");
    assert!(off.contains("t toggle"), "{off}");

    app.on_server(ServerMsg::Web(WebStatus {
        enabled: true,
        url: Some(url.into()),
        pair: pair(url, None),
        reply: true,
        ..Default::default()
    }));
    let on = draw_at(&app, 80, 26);
    assert!(on.contains("phone view: on"), "{on}");
    assert!(on.contains(url), "{on}");
    assert!(on.contains("█▀▀▀▀▀█"), "{on}");

    let short = draw_at(&app, 80, 15);
    assert!(short.contains(url), "{short}");
    assert!(!short.contains("█▀▀▀▀▀█"), "{short}");

    // A narrow screen wraps the address instead of cutting it.
    let narrow = draw_at(&app, 30, 24);
    assert!(!narrow.contains("█▀▀▀▀▀█"), "{narrow}");
    assert!(narrow.contains("0123456789"), "{narrow}");
    assert!(narrow.contains("abcdef"), "{narrow}");

    app.on_server(ServerMsg::Web(WebStatus {
        enabled: false,
        url: None,
        alt_url: None,
        error: Some("cannot listen on 0.0.0.0:7878".into()),
        ..Default::default()
    }));
    let failed = draw_at(&app, 80, 24);
    assert!(failed.contains("cannot listen on"), "{failed}");

    app.on_server(ServerMsg::Web(WebStatus {
        enabled: true,
        url: Some(url.into()),
        alt_url: Some("http://192.168.1.5:7878/pair?c=zz".into()),
        pair: pair(url, Some("http://192.168.1.5:7878/pair?c=zz")),
        reply: true,
        ..Default::default()
    }));
    let both = draw_at(&app, 80, 32);
    assert!(both.contains("on the same Wi-Fi:"), "{both}");
    assert!(both.contains("192.168.1.5"), "{both}");
    assert!(both.contains("█▀▀▀▀▀█"), "{both}");
}

fn draw_at(app: &App, width: u16, height: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    let buffer = term.backend().buffer();
    buffer
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect::<String>()
}

#[test]
fn phone_view_shows_the_code_deadline_and_expiry() {
    use octo_protocol::WebPairCode;
    let mut app = worktree_app(AgentState::Idle, 1);
    app.mode = Mode::PhoneView;
    let pair = |expires_ms, reply| WebPairCode {
        url: "http://10.0.0.2:7878/pair?c=ab".into(),
        alt_url: None,
        reply,
        expires_ms,
    };
    let status = |pair, reply| {
        ServerMsg::Web(WebStatus {
            enabled: true,
            url: Some("http://10.0.0.2:7878/".into()),
            pair,
            reply,
            ..Default::default()
        })
    };
    let far = now_ms() + 3_600_000;
    app.on_server(status(Some(pair(far, false)), true));
    let live = draw_at(&app, 80, 40);
    assert!(live.contains("single use · expires"), "{live}");
    assert!(live.contains("read-only"), "{live}");
    app.on_server(status(Some(pair(far, true)), true));
    assert!(draw_at(&app, 80, 40).contains("can reply"));
    app.on_server(status(Some(pair(1, false)), false));
    let gone = draw_at(&app, 80, 40);
    assert!(gone.contains("code expired, press n"), "{gone}");
    assert!(gone.contains("replies are off in config"), "{gone}");
}

#[test]
fn phone_devices_lists_them_or_says_none() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.mode = Mode::PhoneDevices { selected: 0 };
    app.on_server(ServerMsg::Web(WebStatus {
        enabled: true,
        ..Default::default()
    }));
    assert!(draw_at(&app, 80, 24).contains("no paired devices"));
    app.on_server(ServerMsg::Web(WebStatus {
        enabled: true,
        devices: vec![octo_protocol::WebDevice {
            id: "1a2b3c4d".into(),
            name: "Android · Chrome".into(),
            created_ms: 0,
            last_seen_ms: now_ms(),
            reply: true,
        }],
        ..Default::default()
    }));
    let out = draw_at(&app, 80, 24);
    assert!(out.contains("Android · Chrome"), "{out}");
    assert!(out.contains("1a2b3c4d"), "{out}");
    assert!(out.contains("reply"), "{out}");
    assert!(out.contains("just now"), "{out}");
}
