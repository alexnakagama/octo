//! Tests of the engine, one file per part. The helpers here are used by several.

mod github;
mod input;
mod panes;
mod reports;
mod restore;
mod review;
mod spawn;
mod workspaces;

use super::*;
use std::time::Duration;

use octo_protocol::{Activity, ActivityKind, SpawnRequest, SubagentOp};

fn sh(script: &str) -> SpawnRequest {
    SpawnRequest {
        command: vec!["sh".into(), "-c".into(), script.into()],
        ..SpawnRequest::profile("test")
    }
}

/// Collects events until `pred` matches or the timeout passes.
fn wait_for(
    rx: &mut broadcast::Receiver<EngineEvent>,
    mut pred: impl FnMut(&EngineEvent) -> bool,
) -> Vec<EngineEvent> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(ev) => {
                let done = pred(&ev);
                seen.push(ev);
                if done {
                    return seen;
                }
            }
            Err(broadcast::error::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("event stream error: {e}"),
        }
    }
    panic!("timed out; saw {seen:?}");
}

fn output_text(events: &[EngineEvent], pane: PaneId) -> String {
    let mut s = String::new();
    for ev in events {
        if let EngineEvent::Output { pane: p, data, .. } = ev
            && *p == pane
        {
            s.push_str(&String::from_utf8_lossy(data));
        }
    }
    s
}

fn act(kind: ActivityKind, text: &str) -> Option<Activity> {
    Some(Activity {
        kind,
        text: text.into(),
    })
}

fn queued(engine: &Engine) -> Vec<String> {
    engine.panes()[0].queued.clone()
}

fn start(id: &str) -> SubagentOp {
    SubagentOp::Start {
        id: id.into(),
        kind: "Explore".into(),
        text: "find hooks".into(),
    }
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn in_worktree(repo: &std::path::Path, script: &str) -> SpawnRequest {
    SpawnRequest {
        cwd: Some(repo.to_string_lossy().into_owned()),
        worktree: true,
        ..sh(script)
    }
}

fn wait_for_output(rx: &mut broadcast::Receiver<EngineEvent>, wanted: &str) {
    let mut text = String::new();
    wait_for(rx, |ev| {
        if let EngineEvent::Output { data, .. } = ev {
            text.push_str(&String::from_utf8_lossy(data));
        }
        text.contains(wanted)
    });
}
