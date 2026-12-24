use super::*;
use std::time::Instant;

use octo_protocol::SpawnRequest;
use serde_json::json;

use crate::web::request::MAX_HEAD;
use crate::web::response::{event_frame, events_head};
use crate::web::serve::{MAX_STREAMS, stream_events};

#[test]
fn event_frame_is_one_data_line() {
    let body = json!({ "name": "a\nb" }).to_string();
    let frame = String::from_utf8(event_frame(&body)).unwrap();
    assert_eq!(frame, "data: {\"name\":\"a\\nb\"}\n\n");
}

#[test]
fn event_frame_follows_an_open_ended_head() {
    let head = String::from_utf8(events_head()).unwrap();
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
    for header in [
        "Content-Type: text/event-stream",
        "Cache-Control: no-store",
        "Referrer-Policy: no-referrer",
        "X-Content-Type-Options: nosniff",
        "X-Accel-Buffering: no",
        "Connection: keep-alive",
    ] {
        assert!(head.contains(&format!("\r\n{header}\r\n")), "{header}");
    }
    assert!(!head.contains("Content-Length"));
    assert!(head.ends_with("\r\n\r\nretry: 3000\n\n"));
}

/// Waits for connections to `address` to be refused. A process that another
/// test is starting holds the closed listener's socket until it execs.
async fn refused(address: &str) {
    let until = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect(address).await.is_ok() {
        assert!(Instant::now() < until, "{address} still accepts");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn serves_until_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut web = control(dir.path(), 0);
    let status = web.set(true).await;
    assert!(status.enabled);
    assert_eq!(status.error, None);
    assert_eq!(*web.subscribe().borrow(), status);
    assert_eq!(web.set(true).await, status);

    let address = address_of(status.url.as_deref().unwrap());
    assert!(!address.ends_with(":0"));
    let port = address.rsplit(':').next().unwrap();
    let request = b"GET /api/status HTTP/1.1\r\nHost: x\r\n\r\n";
    let reply = exchange(address, request).await;
    assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
    let token = pair_over_http(&web, address, false).await;
    let request = format!("GET /api/status HTTP/1.1\r\nCookie: octo_{port}={token}\r\n\r\n");
    let reply = exchange(address, request.as_bytes()).await;
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");

    assert_eq!(web.set(false).await, WebStatus::default());
    refused(address).await;
}

#[tokio::test]
async fn events_stream_a_snapshot_then_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut web = control(dir.path(), 0);
    let status = web.set(true).await;
    let address = address_of(status.url.as_deref().unwrap());
    let token = pair_over_http(&web, address, false).await;
    let mut stream = open_events(address, &token).await;
    let first = read_until(&mut stream, "\"panes\":[]").await;
    assert!(first.starts_with("HTTP/1.1 200 OK\r\n"), "{first}");
    assert!(first.contains("text/event-stream"), "{first}");
    let id = web
        .engine
        .spawn(SpawnRequest {
            command: vec!["sleep".into(), "30".into()],
            ..SpawnRequest::profile("pushed")
        })
        .unwrap();
    read_until(&mut stream, "\"profile\":\"pushed\"").await;
    web.engine.close(id).ok();
}

#[tokio::test]
async fn fifth_stream_gets_503() {
    let dir = tempfile::tempdir().unwrap();
    let mut web = control(dir.path(), 0);
    let status = web.set(true).await;
    let address = address_of(status.url.as_deref().unwrap());
    let token = pair_over_http(&web, address, false).await;
    let mut open = Vec::new();
    for _ in 0..MAX_STREAMS {
        let mut stream = open_events(address, &token).await;
        read_until(&mut stream, "data:").await;
        open.push(stream);
    }
    let mut fifth = open_events(address, &token).await;
    let mut reply = String::new();
    fifth.read_to_string(&mut reply).await.unwrap();
    assert!(
        reply.starts_with("HTTP/1.1 503 Service Unavailable"),
        "{reply}"
    );

    // Hanging up gives the place back.
    open.pop();
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let mut stream = open_events(address, &token).await;
        let mut start = [0; 12];
        stream.read_exact(&mut start).await.unwrap();
        if &start == b"HTTP/1.1 200" {
            break;
        }
        assert!(Instant::now() < until, "the place was never freed");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn pairs_and_revokes_through_the_control() {
    let dir = tempfile::tempdir().unwrap();
    let mut web = control(dir.path(), 0);
    // Off: nothing to pair with, and nothing changes.
    let off = web.apply(WebOp::Pair(true)).await;
    assert_eq!(off, WebStatus::default());
    assert_eq!(web.apply(WebOp::Revoke(None)).await, off);

    let on = web.apply(WebOp::Set(true)).await;
    assert!(on.pair.is_none() && on.devices.is_empty());
    let address = address_of(on.url.as_deref().unwrap()).to_owned();

    let status = web.apply(WebOp::Pair(true)).await;
    let pair = status.pair.clone().unwrap();
    assert!(
        pair.url.starts_with(&format!("http://{address}/pair?c=")),
        "{}",
        pair.url
    );
    assert!(pair.reply);
    assert!(pair.expires_ms > now_ms());
    assert_eq!(*web.subscribe().borrow(), status);

    // A new code replaces the old one; cancelling drops it.
    let second = web.apply(WebOp::Pair(false)).await.pair.unwrap();
    assert_ne!(second.url, pair.url);
    assert!(!second.reply);
    assert_eq!(web.apply(WebOp::CancelPair).await.pair, None);

    // Redeeming over HTTP is what lists a device.
    let token = pair_over_http(&web, &address, true).await;
    assert_eq!(token.len(), 32);
    let listed = web.subscribe().borrow().devices.clone();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].reply);
    pair_over_http(&web, &address, false).await;
    let two = web.subscribe().borrow().devices.clone();
    assert_eq!(two.len(), 2);

    let one = web.apply(WebOp::Revoke(Some(two[0].id.clone()))).await;
    assert_eq!(one.devices, vec![two[1].clone()]);
    let port = address.rsplit(':').next().unwrap();
    let request = format!("GET /api/status HTTP/1.1\r\nCookie: octo_{port}={token}\r\n\r\n");
    let reply = exchange(&address, request.as_bytes()).await;
    assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
    assert!(web.apply(WebOp::Revoke(None)).await.devices.is_empty());

    // Turning the page off forgets the code and the address.
    web.apply(WebOp::Pair(false)).await;
    assert_eq!(web.apply(WebOp::Set(false)).await, WebStatus::default());
    assert_eq!(web.apply(WebOp::Pair(false)).await, WebStatus::default());
}

#[tokio::test]
async fn refuses_an_endless_head() {
    let dir = tempfile::tempdir().unwrap();
    let mut web = control(dir.path(), 0);
    let status = web.set(true).await;
    let address = address_of(status.url.as_deref().unwrap());
    let reply = exchange(address, &[b'a'; MAX_HEAD + 1]).await;
    assert!(reply.starts_with("HTTP/1.1 400"), "{reply}");
}

#[tokio::test]
async fn waits_for_the_whole_body() {
    let dir = tempfile::tempdir().unwrap();
    let mut web = control(dir.path(), 0);
    let status = web.set(true).await;
    let address = address_of(status.url.as_deref().unwrap());
    let port = address.rsplit(':').next().unwrap();
    let token = pair_over_http(&web, address, true).await;
    let head = format!(
        "POST /api/panes/1/reply HTTP/1.1\r\nCookie: octo_{port}={token}\r\n\
             X-Octo-Reply: 1\r\nContent-Length: 4\r\n\r\n"
    );
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut reply = [0; 1];
    let early = tokio::time::timeout(Duration::from_millis(100), stream.read(&mut reply)).await;
    assert!(early.is_err(), "answered before the body arrived");
    stream.write_all(b"body").await.unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    assert!(reply.starts_with("HTTP/1.1 404"), "{reply}");
}

#[tokio::test]
async fn a_taken_port_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = taken.local_addr().unwrap().port();
    let status = control(dir.path(), port).set(true).await;
    assert!(!status.enabled);
    assert_eq!(status.url, None);
    assert!(status.error.unwrap().contains("cannot listen"));
}

#[tokio::test]
async fn replies_on_a_lan_bind_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let config = WebConfig {
        enabled: false,
        bind: WebBind::Ip(Ipv4Addr::UNSPECIFIED.into()),
        port: 0,
        reply: true,
        allow_lan_reply: false,
        spawn: false,
        quick_replies: Vec::new(),
        devices_path: dir.path().join("state/web-devices"),
    };
    let engine = Engine::new(EngineConfig::default());
    let mut web = WebControl::new(Some(config), engine, Arc::default());
    let status = web.set(true).await;
    assert!(!status.enabled);
    assert_eq!(status.url, None);
    assert!(status.error.unwrap().contains("allow_lan_reply"));
}

#[tokio::test]
async fn stream_sends_a_snapshot_then_changes() {
    let rig = Rig::new();
    let token = rig.pair(false);
    let (server, mut phone) = tokio::io::duplex(64 * 1024);
    let streaming = stream_events(server, &rig, &token, READ_ONLY);
    let watching = async {
        let first = read_until(&mut phone, "\"panes\":[]").await;
        assert!(first.starts_with("data: {"), "{first}");
        rig.engine.create_workspace(Some("pushed".into()), None);
        read_until(&mut phone, "pushed").await;
        drop(phone);
    };
    let (ended, ()) = tokio::join!(streaming, watching);
    ended.unwrap();
}

#[tokio::test(start_paused = true)]
async fn stream_pings_and_skips_an_unchanged_status() {
    let rig = Rig::new();
    let token = rig.pair(false);
    let (server, mut phone) = tokio::io::duplex(64 * 1024);
    let streaming = stream_events(server, &rig, &token, READ_ONLY);
    let watching = async {
        let mut got = read_until(&mut phone, "data:").await;
        if !got.contains(": ping") {
            got += &read_until(&mut phone, ": ping").await;
        }
        assert_eq!(got.matches("data:").count(), 1, "{got}");
        drop(phone);
    };
    let (ended, ()) = tokio::join!(streaming, watching);
    ended.unwrap();
}

#[tokio::test(start_paused = true)]
async fn stream_ends_when_the_device_is_revoked() {
    let rig = Rig::new();
    let token = rig.pair(false);
    let (server, mut phone) = tokio::io::duplex(64 * 1024);
    let streaming = stream_events(server, &rig, &token, READ_ONLY);
    let watching = async {
        read_until(&mut phone, "data:").await;
        lock(&rig.devices).revoke(None).unwrap();
        let mut rest = String::new();
        phone.read_to_string(&mut rest).await.unwrap();
        assert_eq!(rest, "");
    };
    let both = async { tokio::join!(streaming, watching) };
    let (ended, ()) = tokio::time::timeout(Duration::from_secs(60), both)
        .await
        .unwrap();
    ended.unwrap();
}
