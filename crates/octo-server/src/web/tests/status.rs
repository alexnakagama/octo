use super::*;
use std::time::Instant;

use octo_protocol::{SpawnRequest, TokenUsage};
use serde_json::json;

use crate::web::status::{context_json, status_json};

#[test]
fn status_offers_spawn_only_when_on() {
    let profile = |name: &str| octo_core::profile::AgentProfile {
        name: name.to_owned(),
        ..EngineConfig::default().profiles[0].clone()
    };
    let engine = Engine::new(EngineConfig {
        profiles: vec![profile("claude"), profile("shell"), profile("codex")],
        ..EngineConfig::default()
    });
    let off = status_json(&engine, true, Err(SpawnOff::Config), &[], 0);
    assert_eq!(off["spawn"], false);
    assert_eq!(off["profiles"], json!([]));
    let on = status_json(&engine, true, Ok(()), &[], 0);
    assert_eq!(on["spawn"], true);
    assert_eq!(on["profiles"], json!(["claude", "codex"]));
}

#[test]
fn status_has_the_context_percentage() {
    let usage = |window, used_percent| TokenUsage {
        context: 124_000,
        window,
        used_percent,
        ..TokenUsage::default()
    };
    let context = |usage: TokenUsage| context_json(Some(&usage));
    assert_eq!(context(usage(Some(1_000_000), Some(15))), 15);
    assert_eq!(context(usage(Some(200_000), None)), 62);
    assert_eq!(context(usage(None, None)), Value::Null);
    assert_eq!(context_json(None), Value::Null);
}

#[test]
fn status_offers_quick_replies_only_with_reply() {
    let engine = Engine::new(EngineConfig::default());
    let quick = ["continue".to_owned(), "yes".to_owned()];
    let off = status_json(&engine, false, Err(SpawnOff::Config), &quick, 0);
    assert_eq!(off["quick_replies"], json!([]));
    let on = status_json(&engine, true, Err(SpawnOff::Config), &quick, 0);
    assert_eq!(on["quick_replies"], json!(["continue", "yes"]));
}

#[tokio::test]
async fn tail_carries_colors_and_attributes() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine
        .spawn(SpawnRequest {
            command: vec![
                "sh".into(),
                "-c".into(),
                "printf '\\033[1;31mred\\033[0m plain\\n'; sleep 30".into(),
            ],
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    let json = loop {
        if let Some(json) = tail_json(&engine, id, 5)
            && json["lines"][0].as_array().is_some_and(|l| l.len() >= 2)
        {
            break json;
        }
        assert!(Instant::now() < until, "no output from the pane");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(json["lines"][0][0], json!({"t": "red", "fg": 1, "b": 1}));
    assert_eq!(json["lines"][0][1], json!({"t": " plain"}));
}

#[tokio::test]
async fn tail_reaches_into_history() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine
        .spawn(SpawnRequest {
            command: vec!["sh".into(), "-c".into(), "seq 1 200; sleep 30".into()],
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while !tail_plain(&engine, id, 300).is_some_and(|t| t.ends_with("\n200")) {
        assert!(Instant::now() < until, "no output from the pane");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Line 1 scrolled off the screen long ago but is still in the tail.
    assert!(tail_plain(&engine, id, 300).unwrap().starts_with("1\n2\n"));
}

#[tokio::test]
async fn reports_panes_and_their_screens() {
    let engine = Engine::new(EngineConfig::default());
    let ws = engine.create_workspace(Some("api".into()), None);
    let id = engine
        .spawn(SpawnRequest {
            command: vec![
                "sh".into(),
                "-c".into(),
                "printf 'one\\ntwo\\nthree\\n'; sleep 30".into(),
            ],
            workspace: Some(ws),
            ..SpawnRequest::profile("test")
        })
        .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while !tail_plain(&engine, id, 30).is_some_and(|t| t.contains("three")) {
        assert!(Instant::now() < until, "no output from the pane");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    assert_eq!(tail_plain(&engine, id, 2).as_deref(), Some("two\nthree"));
    assert_eq!(tail_plain(&engine, PaneId(999), 2), None);

    let since = engine.panes()[0].state_since;
    let status = status_json(&engine, false, Err(SpawnOff::Config), &[], since + 5_000);
    let pane = &status["panes"][0];
    assert_eq!(pane["id"], id.0);
    assert_eq!(pane["workspace"], ws.0);
    assert_eq!(pane["since_s"], 5);
    assert_eq!(pane["state_since"], since);
    assert_eq!(pane["activity_kind"], Value::Null);
    assert_eq!(status["reply"], false);
    assert_eq!(pane["todos"], Value::Null);
    let names: Vec<&Value> = status["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| &w["name"])
        .collect();
    assert!(names.contains(&&json!("api")));
    engine.shutdown();
}
