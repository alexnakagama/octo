//! The engine's state as the JSON the page draws.

use octo_core::term::Color;
use octo_core::{Engine, Menu};
use octo_protocol::{ActivityKind, PaneId, PaneInfo, TokenUsage};
use serde_json::{Value, json};

use super::SpawnOff;

/// The workspaces and panes as the page shows them.
pub(super) fn status_json(
    engine: &Engine,
    reply: bool,
    spawn: Result<(), SpawnOff>,
    quick: &[String],
    now_ms: u64,
) -> Value {
    let quick = if reply { quick } else { &[] };
    let mut profiles = if spawn.is_ok() {
        engine.profiles()
    } else {
        Vec::new()
    };
    profiles.retain(|name| name != "shell");
    let workspaces: Vec<Value> = engine
        .workspaces()
        .iter()
        .map(|ws| json!({ "id": ws.id.0, "name": ws.name }))
        .collect();
    let panes: Vec<Value> = engine
        .panes()
        .iter()
        .map(|pane| {
            let mut out = pane_json(pane, now_ms);
            out["menu"] = menu_json(engine.menu(pane.id));
            out
        })
        .collect();
    json!({
        "workspaces": workspaces,
        "panes": panes,
        "reply": reply,
        "spawn": spawn.is_ok(),
        "spawn_off": spawn.err().map(SpawnOff::as_str),
        "profiles": profiles,
        "quick_replies": quick,
    })
}

fn menu_json(menu: Option<Menu>) -> Value {
    let Some(menu) = menu else {
        return Value::Null;
    };
    let options: Vec<Value> = menu
        .options
        .iter()
        .map(|o| json!({ "n": o.n, "label": o.label }))
        .collect();
    json!({
        "id": menu.id,
        "selected": menu.selected,
        "options": options,
        "numbered": menu.numbered,
        "checked": menu.checks.as_ref().map(|c| &c.checked),
        "action": menu.checks.as_ref().map(|c| &c.action),
    })
}

/// How full the context is, in percent, or `null` when unknown.
pub(super) fn context_json(usage: Option<&TokenUsage>) -> Value {
    json!(usage.and_then(TokenUsage::percent))
}

fn pane_json(pane: &PaneInfo, now_ms: u64) -> Value {
    let todos = pane
        .todos
        .as_ref()
        .map(|todos| json!({ "done": todos.done, "total": todos.total, "current": todos.current }));
    let pr = pane
        .pr
        .as_ref()
        .map(|pr| json!({ "number": pr.number, "url": pr.url }));
    let changes = pane
        .changes
        .map(|c| json!({ "added": c.insertions, "removed": c.deletions, "files": c.files }));
    let activity_kind = pane.activity.as_ref().map(|a| match a.kind {
        ActivityKind::Tool => "tool",
        ActivityKind::Permission => "permission",
        ActivityKind::TurnDone => "turn_done",
        ActivityKind::Question => "question",
    });
    json!({
        "id": pane.id.0,
        "name": pane.name,
        "workspace": pane.workspace.0,
        "profile": pane.profile,
        "state": pane.state.label(),
        "since_s": now_ms.saturating_sub(pane.state_since) / 1000,
        "state_since": pane.state_since,
        "activity": pane.activity.as_ref().map(|a| &a.text),
        "activity_kind": activity_kind,
        "todos": todos,
        "branch": pane.branch,
        "pr": pr,
        "changes": changes,
        "context": context_json(pane.usage.as_ref()),
    })
}

fn color_json(color: Color) -> Option<Value> {
    match color {
        Color::Default => None,
        Color::Idx(n) => Some(json!(n)),
        Color::Rgb(r, g, b) => Some(json!(format!("#{r:02x}{g:02x}{b:02x}"))),
    }
}

/// The last `lines` lines of the pane's history and screen as styled runs
/// (`{"lines":[[{"t",…}]]}`, default attributes left out), or `None` without
/// such a pane.
pub(super) fn tail_json(engine: &Engine, pane: PaneId, lines: usize) -> Option<Value> {
    let styled = engine.styled_tail(pane, lines)?;
    let lines: Vec<Vec<Value>> = styled
        .into_iter()
        .map(|line| {
            line.into_iter()
                .map(|run| {
                    let mut out = serde_json::Map::new();
                    out.insert("t".into(), Value::String(run.text));
                    if let Some(fg) = color_json(run.fg) {
                        out.insert("fg".into(), fg);
                    }
                    if let Some(bg) = color_json(run.bg) {
                        out.insert("bg".into(), bg);
                    }
                    for (key, on) in [
                        ("b", run.bold),
                        ("i", run.italic),
                        ("u", run.underline),
                        ("r", run.inverse),
                    ] {
                        if on {
                            out.insert(key.into(), json!(1));
                        }
                    }
                    Value::Object(out)
                })
                .collect()
        })
        .collect();
    Some(json!({ "lines": lines }))
}
