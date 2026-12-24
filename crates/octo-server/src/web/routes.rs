//! What each route does.

use octo_core::{CoreError, Engine};
use octo_protocol::{PaneId, SpawnRequest, WorkspaceId};
use serde::Deserialize;
use serde_json::json;

use super::actions::Act;
use super::request::{Req, Route, parse_head};
use super::response::{refusal, response};
use super::status::{status_json, tail_json};
use super::{Context, Gates, SpawnOff, lock};

/// The page a phone opens.
pub(super) const PAGE: &str = include_str!("index.html");

/// How many lines (history included) the page shows for a pane.
const TAIL_LINES: usize = 300;

/// The most diff text the page is sent; more is cut and flagged.
const WEB_DIFF_BYTES: usize = 256 * 1024;

/// A pane's worktree changes as `{"text","truncated"}`, cut at
/// [`WEB_DIFF_BYTES`] on a character boundary. 404 for an unknown pane, 422
/// with the reason when there is no diff to show.
pub(super) fn diff_json(engine: &Engine, pane: PaneId) -> Vec<u8> {
    match engine.diff(pane) {
        Ok((mut text, mut truncated)) => {
            if text.len() > WEB_DIFF_BYTES {
                let mut end = WEB_DIFF_BYTES;
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                text.truncate(end);
                truncated = true;
            }
            let body = json!({ "text": text, "truncated": truncated }).to_string();
            response(200, "application/json", "", body.as_bytes())
        }
        Err(CoreError::NoSuchPane(_)) => refusal(404),
        Err(e) => response(
            422,
            "text/plain; charset=utf-8",
            "",
            e.to_string().as_bytes(),
        ),
    }
}

/// What the page sends to the reply route: the `state_since` it showed, and
/// either a line of text, a key, or the id of a menu with the option to
/// choose or `cancel`. A menu is checked by its id instead of by `since`.
#[derive(Deserialize)]
struct ReplyBody {
    since: u64,
    text: Option<String>,
    key: Option<String>,
    menu: Option<String>,
    choose: Option<u8>,
    cancel: Option<bool>,
    /// The options to tick in a menu of checkboxes; the rest are unticked.
    check: Option<Vec<u8>>,
}

/// Passes an answer on to the pane, unless it has moved on since the page
/// looked.
fn reply_to(engine: &Engine, pane: PaneId, body: &[u8]) -> Vec<u8> {
    let Ok(answer) = serde_json::from_slice::<ReplyBody>(body) else {
        return refusal(400);
    };
    let choosing = answer.choose.is_some() || answer.cancel.is_some() || answer.check.is_some();
    let sent = match (answer.text, answer.key.as_deref(), answer.menu) {
        (None, None, Some(menu)) => match (answer.choose, answer.cancel, answer.check) {
            (Some(n), None, None) => engine.choose(pane, &menu, Some(n)),
            (None, Some(true), None) => engine.choose(pane, &menu, None),
            (None, None, Some(picks)) => engine.check(pane, &menu, &picks),
            _ => return refusal(400),
        },
        _ if choosing => return refusal(400),
        (Some(text), None, None) => match engine.panes().iter().find(|info| info.id == pane) {
            Some(info) if info.state_since != answer.since => Err(CoreError::Stale),
            Some(_) => engine.queue(pane, text),
            None => Err(CoreError::NoSuchPane(pane)),
        },
        (None, Some(key), None) => {
            let act = match key {
                "1" => Act::Key(b'1'),
                "2" => Act::Key(b'2'),
                "3" => Act::Key(b'3'),
                "deny" => Act::Key(0x1b),
                "stop" => Act::Stop,
                _ => return refusal(400),
            };
            perform(engine, pane, answer.since, &act)
        }
        _ => return refusal(400),
    };
    outcome(sent)
}

/// Does what a button asks (the page's keys go through here too), unless the pane has moved on.
fn perform(engine: &Engine, pane: PaneId, since: u64, act: &Act) -> Result<(), CoreError> {
    match act {
        Act::Key(key) => engine.answer_prompt(pane, since, *key),
        Act::Choose { menu, n } => engine.choose_in_wait(pane, since, menu, *n),
        Act::Stop => engine.interrupt(pane, since),
    }
}

/// The response to an answer that was passed on, or wasn't.
fn outcome(sent: Result<(), CoreError>) -> Vec<u8> {
    match sent {
        Ok(()) => refusal(204),
        Err(CoreError::NoSuchPane(_)) => refusal(404),
        Err(CoreError::Stale) => refusal(409),
        Err(CoreError::Queue(why)) => {
            response(422, "text/plain; charset=utf-8", "", why.as_bytes())
        }
        Err(e) => response(
            422,
            "text/plain; charset=utf-8",
            "",
            e.to_string().as_bytes(),
        ),
    }
}

/// Closes the pane as the TUI does. 204 when it is gone, 200 with the notice
/// when its worktree or branch was kept.
fn close_pane(engine: &Engine, pane: PaneId) -> Vec<u8> {
    match engine.close(pane) {
        Ok(None) => refusal(204),
        Ok(Some(notice)) => response(200, "text/plain; charset=utf-8", "", notice.as_bytes()),
        Err(CoreError::NoSuchPane(_)) => refusal(404),
        Err(e) => response(
            422,
            "text/plain; charset=utf-8",
            "",
            e.to_string().as_bytes(),
        ),
    }
}

/// What the page sends to the spawn route. There is no way to say what to
/// run or where: only a configured profile and an existing workspace.
#[derive(Deserialize)]
struct SpawnBody {
    workspace: u32,
    profile: String,
    prompt: String,
    name: Option<String>,
}

/// Starts an agent on a task and answers with its pane id.
fn spawn_agent(engine: &Engine, body: &[u8]) -> Vec<u8> {
    let Ok(asked) = serde_json::from_slice::<SpawnBody>(body) else {
        return refusal(400);
    };
    let prompt = asked.prompt.trim();
    if prompt.is_empty() || asked.profile == "shell" {
        return refusal(400);
    }
    let name = asked.name.as_deref().map(str::trim);
    let request = SpawnRequest {
        workspace: Some(WorkspaceId(asked.workspace)),
        prompt: Some(prompt.to_owned()),
        name: name.filter(|name| !name.is_empty()).map(str::to_owned),
        worktree: false,
        ..SpawnRequest::profile(asked.profile)
    };
    match engine.spawn(request) {
        Ok(pane) => {
            let body = json!({ "pane": pane.0 }).to_string();
            response(200, "application/json", "", body.as_bytes())
        }
        Err(CoreError::UnknownProfile(_)) => refusal(400),
        Err(CoreError::NoSuchWorkspace(_)) => refusal(404),
        Err(e) => response(
            500,
            "text/plain; charset=utf-8",
            "",
            e.to_string().as_bytes(),
        ),
    }
}

/// The page shown to a phone whose code is used up or expired.
const NOT_PAIRED: &str = "<!doctype html><meta charset=utf-8>\
<meta name=viewport content=\"width=device-width,initial-scale=1\">\
<title>octo</title><p>This code has expired or was already used. \
Scan the QR code in octo again.";

/// How a request is answered.
pub(super) enum Answer {
    /// A whole response, after which the connection is closed.
    Full(Vec<u8>),
    /// The response comes from running git, which must not stall a tokio worker.
    Git(GitJob),
    /// A stream of status events for the device holding `cookie`.
    Events { cookie: String, gates: Gates },
}

/// An allowed request that runs git.
pub(super) enum GitJob {
    Diff(PaneId),
    Close(PaneId),
}

impl GitJob {
    /// Blocks until git is done.
    pub(super) fn run(self, engine: &Engine) -> Vec<u8> {
        match self {
            GitJob::Diff(pane) => diff_json(engine, pane),
            GitJob::Close(pane) => close_pane(engine, pane),
        }
    }
}

/// The answer to the request starting with `head`. Everything but the page
/// itself and a notification's button needs a paired device's cookie.
pub(super) fn answer(context: &Context, head: &[u8], body: &[u8], now_ms: u64) -> Answer {
    let Context { engine, gates, .. } = context;
    let req = match parse_head(head, context.port) {
        Ok(req) => req,
        Err(reject) => return Answer::Full(refusal(reject.code())),
    };
    match &req.route {
        Route::Act(token) => {
            return Answer::Full(act(context, &req, token, now_ms));
        }
        Route::Page => {
            let page = response(200, "text/html; charset=utf-8", "", PAGE.as_bytes());
            return Answer::Full(page);
        }
        Route::Pair => return Answer::Full(pair(context, &req, now_ms)),
        _ => {}
    }
    let paired = req
        .cookie
        .as_deref()
        .and_then(|cookie| lock(&context.devices).check(cookie, now_ms));
    let Some(device_reply) = paired else {
        return Answer::Full(refusal(403));
    };
    // What this device may do: the config's gates and its own permission.
    let allowed = Gates {
        reply: gates.reply && device_reply,
        // The config's reason wins: pairing again alone wouldn't help.
        spawn: gates.spawn.and(if device_reply {
            Ok(())
        } else {
            Err(SpawnOff::Device)
        }),
    };
    let full = match req.route {
        Route::Events => {
            return Answer::Events {
                cookie: req.cookie.unwrap_or_default(),
                gates: allowed,
            };
        }
        Route::Page | Route::Pair | Route::Act(_) => refusal(404),
        Route::Status => {
            let body = status_json(engine, allowed.reply, allowed.spawn, &context.quick, now_ms)
                .to_string();
            response(200, "application/json", "", body.as_bytes())
        }
        Route::Tail(pane) => match tail_json(engine, pane, TAIL_LINES) {
            Some(body) => response(200, "application/json", "", body.to_string().as_bytes()),
            None => refusal(404),
        },
        Route::Diff(pane) => return Answer::Git(GitJob::Diff(pane)),
        Route::Reply(_) if !gates.reply => refusal(404),
        Route::Reply(_) if !device_reply || !req.reply_header => refusal(403),
        Route::Reply(pane) => reply_to(engine, pane, body),
        Route::Close(_) if !gates.reply => refusal(404),
        Route::Close(_) if !device_reply || !req.reply_header => refusal(403),
        Route::Close(pane) => return Answer::Git(GitJob::Close(pane)),
        Route::Spawn if gates.spawn.is_err() => refusal(404),
        Route::Spawn if !device_reply || !req.reply_header => refusal(403),
        Route::Spawn => spawn_agent(engine, body),
    };
    Answer::Full(full)
}

/// Does what a notification's button says. Its token stands in for a cookie,
/// which the app showing the notification doesn't have.
fn act(context: &Context, req: &Req, token: &str, now_ms: u64) -> Vec<u8> {
    if !context.gates.reply {
        return refusal(404);
    }
    if !req.reply_header {
        return refusal(403);
    }
    // Unlocked again before the engine is asked anything.
    let taken = lock(&context.actions).take(token, now_ms);
    match taken {
        Some((pane, since, act)) => outcome(perform(&context.engine, pane, since, &act)),
        None => refusal(403),
    }
}

/// Trades a pairing code for a cookie, or says to scan again.
fn pair(context: &Context, req: &Req, now_ms: u64) -> Vec<u8> {
    let not_paired = || response(403, "text/html; charset=utf-8", "", NOT_PAIRED.as_bytes());
    let Some(code) = req.code.as_deref() else {
        return not_paired();
    };
    let mut devices = lock(&context.devices);
    match devices.redeem(code, &req.user_agent, now_ms) {
        Ok(Some(token)) => {
            let listed = devices.listed();
            context.status.send_modify(|status| {
                status.pair = None;
                status.devices = listed;
            });
            let cookie = format!(
                "Location: /\r\nSet-Cookie: octo_{}={token}; Path=/; HttpOnly; \
                 SameSite=Strict; Max-Age=2592000\r\n",
                context.port
            );
            response(303, "text/plain", &cookie, b"")
        }
        Ok(None) => not_paired(),
        Err(e) => {
            tracing::warn!("cannot pair a device: {e}");
            not_paired()
        }
    }
}
