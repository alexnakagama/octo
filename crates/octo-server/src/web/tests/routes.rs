use super::*;
use std::time::Instant;

use octo_protocol::{ActivityKind, HookEvent, SpawnRequest, WorkspaceId};
use serde_json::json;

use crate::web::response::response;
use crate::web::routes::{PAGE, diff_json};
use crate::web::status::status_json;

fn body_of(response: &[u8]) -> (String, String) {
    let text = String::from_utf8(response.to_vec()).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    (head.lines().next().unwrap().to_owned(), body.to_owned())
}

#[tokio::test]
async fn diff_needs_a_pane_with_a_worktree() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine
        .spawn(SpawnRequest {
            command: vec!["sleep".into(), "30".into()],
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let (status, _) = body_of(&diff_json(&engine, PaneId(999)));
    assert!(status.contains("404"), "{status}");
    let (status, why) = body_of(&diff_json(&engine, id));
    assert!(status.contains("422"), "{status}");
    assert!(!why.is_empty());
}

#[tokio::test]
async fn diff_of_a_worktree_is_json() {
    let repo = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(repo.path())
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?} failed");
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "octo"]);
    git(&["config", "user.email", "octo@localhost"]);
    git(&["config", "commit.gpgsign", "false"]);
    git(&["commit", "-q", "--allow-empty", "-m", "init"]);
    let engine = Engine::new(EngineConfig::default());
    let id = engine
        .spawn(SpawnRequest {
            command: vec![
                "sh".into(),
                "-c".into(),
                "echo work > new.txt; sleep 30".into(),
            ],
            cwd: Some(repo.path().to_str().unwrap().to_owned()),
            worktree: true,
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    let body = loop {
        let (status, body) = body_of(&diff_json(&engine, id));
        if status.contains("200") && body.contains("new.txt") {
            break body;
        }
        assert!(Instant::now() < until, "no diff: {status} {body}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let json: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["truncated"], false);
    engine.close(id).ok();
}

#[test]
fn responses_are_not_cached_and_close() {
    let text = String::from_utf8(response(403, "text/plain", "", b"no")).unwrap();
    assert!(text.starts_with("HTTP/1.1 403 Forbidden\r\n"));
    assert!(text.contains("Content-Length: 2\r\n"));
    assert!(text.contains("Cache-Control: no-store\r\n"));
    assert!(text.contains("Connection: close\r\n"));
    assert!(text.ends_with("\r\n\r\nno"));
    let see = response(303, "text/plain", "Location: /\r\n", b"");
    let see = String::from_utf8(see).unwrap();
    assert!(see.starts_with("HTTP/1.1 303 See Other\r\n"));
    assert!(see.contains("\r\nLocation: /\r\nConnection: close\r\n"));
}

async fn closed(stream: &mut TcpStream) {
    let mut rest = Vec::new();
    let read = stream.read_to_end(&mut rest);
    // A reset is as good as an end.
    let _ = tokio::time::timeout(Duration::from_secs(15), read)
        .await
        .expect("the stream stayed open");
}

#[tokio::test]
async fn events_end_when_device_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let mut web = control(dir.path(), 0);
    let status = web.set(true).await;
    let address = address_of(status.url.as_deref().unwrap()).to_owned();
    let token = pair_over_http(&web, &address, false).await;
    let mut stream = open_events(&address, &token).await;
    read_until(&mut stream, "data:").await;
    web.apply(WebOp::Revoke(None)).await;
    web.engine.create_workspace(Some("secret".into()), None);
    let mut rest = String::new();
    let read = stream.read_to_string(&mut rest);
    tokio::time::timeout(Duration::from_secs(15), read)
        .await
        .expect("the stream stayed open")
        .unwrap();
    assert!(!rest.contains("secret"), "{rest}");
}

#[tokio::test]
async fn events_end_when_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut web = control(dir.path(), 0);
    let status = web.set(true).await;
    let address = address_of(status.url.as_deref().unwrap());
    let token = pair_over_http(&web, address, false).await;
    let mut stream = open_events(address, &token).await;
    read_until(&mut stream, "data:").await;
    web.set(false).await;
    closed(&mut stream).await;
}

#[test]
fn pairs_once_then_serves_by_cookie() {
    let rig = Rig::new();
    // The page is public; nothing else is.
    let page = rig.get("/", "");
    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(page.contains("Content-Type: text/html"));
    assert!(page.ends_with(PAGE));
    assert!(rig.get("/api/status", "").starts_with("HTTP/1.1 403"));
    assert!(
        rig.get("/api/status?t=guess", "")
            .starts_with("HTTP/1.1 403")
    );
    let guess = "Cookie: octo_7878=guess\r\n";
    assert!(rig.get("/api/status", guess).starts_with("HTTP/1.1 403"));

    let code = lock(&rig.devices).new_code(false, now_ms()).unwrap();
    rig.status.send_modify(|s| {
        s.pair = Some(octo_protocol::WebPairCode {
            url: String::new(),
            alt_url: None,
            reply: false,
            expires_ms: 0,
        })
    });
    let ua = "User-Agent: Mozilla/5.0 (iPhone; CPU iPhone OS 17_5) Safari/604.1\r\n";
    let paired = rig.get(&format!("/pair?c={code}"), ua);
    assert!(paired.starts_with("HTTP/1.1 303 See Other\r\n"), "{paired}");
    assert!(paired.contains("\r\nLocation: /\r\n"), "{paired}");
    assert!(
        paired.contains("; Path=/; HttpOnly; SameSite=Strict; Max-Age=2592000\r\n"),
        "{paired}"
    );
    let token = paired.split("octo_7878=").nth(1).unwrap();
    let token = token.split(';').next().unwrap();
    assert_eq!(token.len(), 32);
    let seen = rig.status.borrow().clone();
    assert_eq!(seen.pair, None);
    assert_eq!(seen.devices.len(), 1);
    assert_eq!(seen.devices[0].name, "iPhone · Safari");

    // The code is spent.
    let again = rig.get(&format!("/pair?c={code}"), ua);
    assert!(again.starts_with("HTTP/1.1 403"), "{again}");
    assert!(again.contains("Scan the QR code"), "{again}");
    assert!(rig.get("/pair", "").starts_with("HTTP/1.1 403"));

    let cookie = format!("Cookie: octo_7878={token}\r\n");
    let status = rig.get("/api/status", &cookie);
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    assert!(status.contains("\"reply\":false"), "{status}");
    assert!(
        rig.get("/api/panes/9/tail", &cookie)
            .starts_with("HTTP/1.1 404")
    );
    // A cookie of another session's port is no use here.
    let other = format!("Cookie: octo_9={token}\r\n");
    assert!(rig.get("/api/status", &other).starts_with("HTTP/1.1 403"));
}

#[test]
fn events_need_a_paired_device() {
    let rig = Rig::new();
    assert!(rig.get("/api/events", "").starts_with("HTTP/1.1 403"));
    let guess = "Cookie: octo_7878=guess\r\n";
    assert!(rig.get("/api/events", guess).starts_with("HTTP/1.1 403"));
    for (device, on, want) in [
        (false, true, false),
        (true, true, true),
        (true, false, false),
    ] {
        let token = rig.pair(device);
        let head = format!("GET /api/events HTTP/1.1\r\nCookie: octo_7878={token}\r\n\r\n");
        let context = Context {
            gates: Gates {
                reply: on,
                spawn: Err(SpawnOff::Config),
            },
            ..rig.context.clone()
        };
        let answered = answer(&context, head.as_bytes(), b"", now_ms());
        let Answer::Events { cookie, gates } = answered else {
            panic!("expected a stream");
        };
        assert_eq!((cookie, gates.reply), (token, want));
    }
}

#[test]
fn read_only_devices_cannot_reply() {
    let rig = Rig::new();
    let read = rig.pair(false);
    let write = rig.pair(true);
    let status = |token: &str, on| {
        let head = format!("GET /api/status HTTP/1.1\r\nCookie: octo_7878={token}\r\n\r\n");
        rig.ask(&head, b"", on)
    };
    assert!(status(&read, true).contains("\"reply\":false"));
    assert!(status(&write, true).contains("\"reply\":true"));
    assert!(status(&write, false).contains("\"reply\":false"));

    let reply = |token: &str, on| {
        let head = format!(
            "POST /api/panes/1/reply HTTP/1.1\r\nCookie: octo_7878={token}\r\n\
                 X-Octo-Reply: 1\r\nContent-Length: 2\r\n\r\n"
        );
        rig.ask(&head, b"{}", on)
    };
    assert!(reply(&read, true).starts_with("HTTP/1.1 403"));
    assert!(reply(&write, false).starts_with("HTTP/1.1 404"));
    // Past the permission checks, the body is what is refused.
    assert!(reply(&write, true).starts_with("HTTP/1.1 400"));
    assert!(reply("nope", true).starts_with("HTTP/1.1 403"));
}

const SPAWNING: Gates = Gates {
    reply: true,
    spawn: Ok(()),
};

/// A rig whose `test` profile prints the prompt it was started with.
fn spawning_rig() -> (Rig, WorkspaceId) {
    let profile = octo_core::profile::AgentProfile {
        name: "test".into(),
        command: vec![
            "sh".into(),
            "-c".into(),
            r#"printf 'got:%s' "$1"; sleep 30"#.into(),
        ],
        hooks: octo_core::profile::AgentHooks::None,
        env: Vec::new(),
        prompt: octo_core::profile::PromptMode::Argument,
    };
    let mut rig = Rig::new();
    rig.context.engine = Engine::new(EngineConfig {
        profiles: vec![profile],
        ..EngineConfig::default()
    });
    rig.engine.create_workspace(Some("first".into()), None);
    rig.engine.create_workspace(Some("second".into()), None);
    let workspace = rig.engine.workspaces().last().unwrap().id;
    (rig, workspace)
}

#[tokio::test]
async fn the_spawn_route_starts_an_agent_with_its_prompt() {
    let (rig, workspace) = spawning_rig();
    let token = rig.pair(true);
    let body = json!({
        "workspace": workspace.0,
        "profile": "test",
        "prompt": "  fix the build  ",
        "name": "fixer",
    });
    let out = rig.start(&token, "X-Octo-Reply: 1\r\n", SPAWNING, &body);
    assert!(out.starts_with("HTTP/1.1 200 OK\r\n"), "{out}");
    let panes = rig.engine.panes();
    assert_eq!(panes.len(), 1);
    assert_eq!(panes[0].name, "fixer");
    assert_eq!(panes[0].workspace, workspace);
    let id = panes[0].id;
    assert!(out.ends_with(&format!("{{\"pane\":{}}}", id.0)), "{out}");
    let until = Instant::now() + Duration::from_secs(10);
    while !tail_plain(&rig.engine, id, 30).is_some_and(|t| t.contains("got:fix the build")) {
        assert!(Instant::now() < until, "the agent never got its prompt");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    rig.engine.close(id).ok();

    // A blank name is left to the engine.
    let body = json!({
        "workspace": workspace.0, "profile": "test", "prompt": "again", "name": "  ",
    });
    let out = rig.start(&token, "X-Octo-Reply: 1\r\n", SPAWNING, &body);
    assert!(out.starts_with("HTTP/1.1 200"), "{out}");
    let panes = rig.engine.panes();
    let pane = panes.iter().find(|pane| pane.id != id).unwrap();
    assert_eq!(pane.name, "test");
    rig.engine.close(pane.id).ok();
}

#[test]
fn the_spawn_route_is_gated() {
    let (rig, workspace) = spawning_rig();
    let write = rig.pair(true);
    let read = rig.pair(false);
    let header = "X-Octo-Reply: 1\r\n";
    let good = json!({ "workspace": workspace.0, "profile": "test", "prompt": "hi" });
    let off = Gates {
        reply: true,
        spawn: Err(SpawnOff::Config),
    };
    let code = |token: &str, headers: &str, gates, body: &Value| {
        rig.start(token, headers, gates, body)[9..12].to_owned()
    };
    assert_eq!(code(&write, header, off, &good), "404");
    assert_eq!(code(&read, header, SPAWNING, &good), "403");
    assert_eq!(code(&write, "", SPAWNING, &good), "403");
    assert_eq!(code("nope", header, SPAWNING, &good), "403");

    let with = |key: &str, value: Value| {
        let mut body = good.clone();
        body[key] = value;
        code(&write, header, SPAWNING, &body)
    };
    assert_eq!(with("profile", json!("shell")), "400");
    assert_eq!(with("profile", json!("unknown")), "400");
    assert_eq!(with("prompt", json!("   ")), "400");
    assert_eq!(with("workspace", json!("one")), "400");
    assert_eq!(with("workspace", json!(9999)), "404");
    assert!(rig.engine.panes().is_empty());
}

#[test]
fn the_status_says_why_spawning_is_off() {
    let (rig, _) = spawning_rig();
    let write = rig.pair(true);
    let read = rig.pair(false);
    let off = Gates {
        reply: true,
        spawn: Err(SpawnOff::Config),
    };
    let why = |token: &str, gates| {
        let head = format!("GET /api/status HTTP/1.1\r\nCookie: octo_7878={token}\r\n\r\n");
        let out = rig.ask_gates(&head, &[], gates);
        let body = out.split("\r\n\r\n").nth(1).unwrap();
        serde_json::from_str::<Value>(body).unwrap()["spawn_off"].clone()
    };
    assert_eq!(why(&write, SPAWNING), Value::Null);
    assert_eq!(why(&read, SPAWNING), "device");
    assert_eq!(why(&write, off), "config");
    // Pairing again wouldn't be enough, so the config is named first.
    assert_eq!(why(&read, off), "config");
}

#[tokio::test]
async fn the_act_route_answers_once() {
    let rig = Rig::new();
    let engine = &rig.engine;
    let id = engine
        .spawn(SpawnRequest {
            command: vec!["sh".into(), "-c".into(), "sleep 30".into()],
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let prompt = octo_protocol::Activity {
        kind: ActivityKind::Permission,
        text: "needs permission".into(),
    };
    engine
        .hook(id, HookEvent::Waiting, None, Some(prompt))
        .unwrap();
    let token = rig.button(id, engine.panes()[0].state_since);
    let ok = "X-Octo-Reply: 1\r\n";
    assert_eq!(rig.press(&token, ok, true), "204");
    assert_eq!(rig.press(&token, ok, true), "403");
    assert_eq!(rig.press("unknown", ok, true), "403");
    engine.shutdown();
}

#[test]
fn the_act_route_needs_reply_on() {
    let rig = Rig::new();
    let token = rig.button(PaneId(999), 0);
    let ok = "X-Octo-Reply: 1\r\n";
    assert_eq!(rig.press(&token, ok, false), "404");
    assert_eq!(rig.press(&token, "", true), "403");
    // Neither refusal spent the token.
    assert!(lock(&rig.actions).take(&token, now_ms()).is_some());
}

#[tokio::test]
async fn a_stale_act_is_409() {
    let rig = Rig::new();
    let engine = &rig.engine;
    let id = engine
        .spawn(SpawnRequest {
            command: vec!["sh".into(), "-c".into(), "sleep 30".into()],
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    let token = rig.button(id, engine.panes()[0].state_since - 1);
    assert_eq!(rig.press(&token, "X-Octo-Reply: 1\r\n", true), "409");
    engine.shutdown();
}

#[tokio::test]
async fn the_reply_route_checks_before_it_types() {
    let rig = Rig::new();
    let token = rig.pair(true);
    let engine = &rig.engine;
    let id = engine
        .spawn(SpawnRequest {
            command: vec!["sh".into(), "-c".into(), "sleep 30".into()],
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let since = engine.panes()[0].state_since;
    let send = |pane: PaneId, on: bool, header: &str, body: &str| {
        let head = format!(
            "POST /api/panes/{pane}/reply HTTP/1.1\r\n\
                 Cookie: octo_7878={token}\r\n\
                 Content-Length: {}\r\n{header}\r\n",
            body.len()
        );
        rig.ask(&head, body.as_bytes(), on)
    };
    let ok = "X-Octo-Reply: 1\r\n";
    let text = format!(r#"{{"since":{since},"text":"hi"}}"#);
    let code = |reply: String| reply[9..12].to_owned();

    assert_eq!(code(send(id, false, ok, &text)), "404");
    assert_eq!(code(send(id, true, "", &text)), "403");
    assert_eq!(code(send(PaneId(999), true, ok, &text)), "404");
    for bad in [
        "nonsense".to_owned(),
        format!(r#"{{"since":{since}}}"#),
        format!(r#"{{"since":{since},"text":"a","key":"1"}}"#),
        format!(r#"{{"since":{since},"key":"y"}}"#),
    ] {
        assert_eq!(code(send(id, true, ok, &bad)), "400", "{bad}");
    }
    let old = format!(r#"{{"since":{},"text":"hi"}}"#, since - 1);
    assert_eq!(code(send(id, true, ok, &old)), "409");

    let empty = send(id, true, ok, &format!(r#"{{"since":{since},"text":" "}}"#));
    assert!(empty.starts_with("HTTP/1.1 422"), "{empty}");
    assert!(empty.ends_with("\r\n\r\nit is empty"), "{empty}");
    let key = format!(r#"{{"since":{since},"key":"deny"}}"#);
    assert_eq!(code(send(id, true, ok, &key)), "422");
    assert_eq!(code(send(id, true, ok, &text)), "204");
    engine.shutdown();
}

#[tokio::test]
async fn the_reply_route_stops_a_working_agent() {
    let rig = Rig::new();
    let read = rig.pair(false);
    let write = rig.pair(true);
    let engine = &rig.engine;
    let id = engine
        .spawn(SpawnRequest {
            command: vec!["sh".into(), "-c".into(), "sleep 30".into()],
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let stop = |token: &str, since: u64| {
        let body = format!(r#"{{"since":{since},"key":"stop"}}"#);
        let head = format!(
            "POST /api/panes/{id}/reply HTTP/1.1\r\n\
                 Cookie: octo_7878={token}\r\nX-Octo-Reply: 1\r\n\
                 Content-Length: {}\r\n\r\n",
            body.len()
        );
        rig.ask(&head, body.as_bytes(), true)[9..12].to_owned()
    };
    let since = || engine.panes()[0].state_since;

    engine.hook(id, HookEvent::Idle, None, None).unwrap();
    assert_eq!(stop(&write, since()), "422");
    engine.hook(id, HookEvent::Working, None, None).unwrap();
    assert_eq!(stop(&read, since()), "403");
    assert_eq!(stop(&write, since() - 1), "409");
    assert_eq!(stop(&write, since()), "204");
    engine.shutdown();
}

#[tokio::test]
async fn the_close_route_removes_the_pane() {
    let rig = Rig::new();
    let read = rig.pair(false);
    let write = rig.pair(true);
    let engine = &rig.engine;
    let id = engine
        .spawn(SpawnRequest {
            command: vec!["sh".into(), "-c".into(), "sleep 30".into()],
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let close = |token: &str, on: bool, header: &str| {
        let head = format!(
            "POST /api/panes/{id}/close HTTP/1.1\r\n\
                 Cookie: octo_7878={token}\r\n\
                 Content-Length: 2\r\n{header}\r\n"
        );
        rig.ask(&head, b"{}", on)[9..12].to_owned()
    };
    let ok = "X-Octo-Reply: 1\r\n";

    assert_eq!(close(&write, false, ok), "404");
    assert_eq!(close(&read, true, ok), "403");
    assert_eq!(close(&write, true, ""), "403");
    assert_eq!(engine.panes().len(), 1);
    assert_eq!(close(&write, true, ok), "204");
    assert!(engine.panes().is_empty());
    assert_eq!(close(&write, true, ok), "404");
    engine.shutdown();
}

#[tokio::test]
async fn the_reply_route_picks_from_the_menu_on_screen() {
    let rig = Rig::new();
    let token = rig.pair(true);
    let read = rig.pair(false);
    let engine = &rig.engine;
    let script = "stty -echo; printf '> 1. Yes\\n  2. No\\n\\nEsc to cancel'; cat -v";
    let id = engine
        .spawn(SpawnRequest {
            command: vec!["sh".into(), "-c".into(), script.into()],
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let wait_for = async |want: &str| {
        let until = Instant::now() + Duration::from_secs(10);
        while !tail_plain(engine, id, 30).is_some_and(|t| t.contains(want)) {
            assert!(Instant::now() < until, "the pane never showed {want}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    wait_for("Esc to cancel").await;
    let status = status_json(engine, true, Err(SpawnOff::Config), &[], now_ms());
    assert_eq!(status["panes"][0]["menu"], Value::Null);

    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    let status = status_json(engine, true, Err(SpawnOff::Config), &[], now_ms());
    let menu = &status["panes"][0]["menu"];
    assert_eq!(menu["selected"], 0);
    assert_eq!(menu["numbered"], true);
    assert_eq!(
        (&menu["checked"], &menu["action"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(
        menu["options"],
        json!([{ "n": 1, "label": "Yes" }, { "n": 2, "label": "No" }])
    );
    let menu = menu["id"].as_str().unwrap().to_owned();

    let since = engine.panes()[0].state_since;
    let send = |token: &str, rest: &str| {
        let body = format!(r#"{{"since":{since},{rest}}}"#);
        let head = format!(
            "POST /api/panes/{id}/reply HTTP/1.1\r\n\
                 Cookie: octo_7878={token}\r\n\
                 X-Octo-Reply: 1\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        rig.ask(&head, body.as_bytes(), true)[9..12].to_owned()
    };
    let m = format!(r#""menu":"{menu}""#);
    for bad in [
        m.clone(),
        format!(r#"{m},"choose":2,"cancel":true"#),
        format!(r#"{m},"cancel":false"#),
        format!(r#"{m},"choose":2,"text":"a""#),
        format!(r#"{m},"choose":2,"key":"1""#),
        format!(r#"{m},"choose":2,"check":[1]"#),
        format!(r#"{m},"check":[1],"cancel":true"#),
        format!(r#"{m},"check":"1""#),
        r#""check":[1]"#.to_owned(),
        r#""choose":2"#.to_owned(),
        r#""text":"a","cancel":true"#.to_owned(),
    ] {
        assert_eq!(send(&token, &bad), "400", "{bad}");
    }
    let choose = format!(r#"{m},"choose":2"#);
    assert_eq!(send(&read, &choose), "403");
    assert_eq!(send(&token, r#""menu":"0000","choose":2"#), "409");
    assert_eq!(send(&token, &format!(r#"{m},"choose":7"#)), "422");
    // Not a menu of checkboxes.
    assert_eq!(send(&token, &format!(r#"{m},"check":[1]"#)), "422");
    assert_eq!(send(&token, &choose), "204");
    engine.write(id, b"\r".to_vec()).unwrap();
    wait_for("Esc to cancel2").await;
    engine.shutdown();
}

#[tokio::test]
async fn the_reply_route_ticks_checkboxes() {
    let rig = Rig::new();
    let token = rig.pair(true);
    let engine = &rig.engine;
    let script = "stty -echo; \
             printf '> 1. [ ] Logs\\n  2. [x] Metrics\\n     Next\\n\\nesc to cancel'; cat -v";
    let id = engine
        .spawn(SpawnRequest {
            command: vec!["sh".into(), "-c".into(), script.into()],
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while !tail_plain(engine, id, 30).is_some_and(|t| t.contains("esc to cancel")) {
        assert!(Instant::now() < until, "the menu never showed");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    let status = status_json(engine, true, Err(SpawnOff::Config), &[], now_ms());
    let menu = &status["panes"][0]["menu"];
    assert_eq!(menu["checked"], json!([false, true]));
    assert_eq!(menu["action"], "Next");

    let body = json!({
        "since": engine.panes()[0].state_since,
        "menu": menu["id"],
        "check": [1],
    })
    .to_string();
    let head = format!(
        "POST /api/panes/{id}/reply HTTP/1.1\r\nCookie: octo_7878={token}\r\n\
             X-Octo-Reply: 1\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    assert_eq!(&rig.ask(&head, body.as_bytes(), true)[9..12], "204");
    // Tick Logs, untick Metrics, go to Next.
    let until = Instant::now() + Duration::from_secs(10);
    while !tail_plain(engine, id, 30).is_some_and(|t| t.contains("cancel ^[[B ^[[B")) {
        assert!(Instant::now() < until, "the keys never arrived");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    engine.shutdown();
}
