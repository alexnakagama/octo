//! Tests of the phone view, one file per part. The helpers here are used by several.

mod address;
mod page;
mod request;
mod routes;
mod serve;
mod status;

use super::*;
use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use octo_core::EngineConfig;
use octo_protocol::PaneId;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::web::actions::Act;
use crate::web::routes::{Answer, answer};
use crate::web::status::tail_json;

fn control(dir: &Path, port: u16) -> WebControl {
    let config = WebConfig {
        enabled: false,
        bind: WebBind::Ip(Ipv4Addr::LOCALHOST.into()),
        port,
        reply: false,
        allow_lan_reply: false,
        spawn: false,
        quick_replies: Vec::new(),
        devices_path: dir.join("state/web-devices"),
    };
    WebControl::new(
        Some(config),
        Engine::new(EngineConfig::default()),
        Arc::default(),
    )
}

/// The `host:port` of an advertised URL.
fn address_of(url: &str) -> &str {
    url.strip_prefix("http://")
        .and_then(|rest| rest.strip_suffix('/'))
        .unwrap()
}

/// Pairs a device through the socket; its cookie value.
async fn pair_over_http(web: &WebControl, address: &str, reply: bool) -> String {
    let devices = web.devices.as_ref().unwrap();
    let code = lock(devices).new_code(reply, now_ms()).unwrap();
    let request = format!("GET /pair?c={code} HTTP/1.1\r\nHost: x\r\n\r\n");
    let out = exchange(address, request.as_bytes()).await;
    assert!(out.starts_with("HTTP/1.1 303"), "{out}");
    let port = address.rsplit(':').next().unwrap();
    let cookie = out.split(&format!("octo_{port}=")).nth(1).unwrap();
    cookie.split(';').next().unwrap().to_owned()
}

async fn exchange(address: &str, request: &[u8]) -> String {
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(request).await.unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    reply
}

/// Asks `address` for the event stream as the device holding `token`.
async fn open_events(address: &str, token: &str) -> TcpStream {
    let port = address.rsplit(':').next().unwrap();
    let request = format!("GET /api/events HTTP/1.1\r\nCookie: octo_{port}={token}\r\n\r\n");
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    stream
}

const READ_ONLY: Gates = Gates {
    reply: false,
    spawn: Err(SpawnOff::Config),
};

/// A device store and status, and a way to ask `answer` things.
struct Rig {
    _dir: tempfile::TempDir,
    context: Context,
}

impl std::ops::Deref for Rig {
    type Target = Context;

    fn deref(&self) -> &Context {
        &self.context
    }
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let devices = Devices::load(&dir.path().join("web-devices"), now_ms()).unwrap();
        Rig {
            _dir: dir,
            context: Context {
                engine: Engine::new(EngineConfig::default()),
                devices: Arc::new(Mutex::new(devices)),
                actions: Arc::default(),
                status: Arc::new(watch::channel(WebStatus::default()).0),
                port: 7878,
                gates: READ_ONLY,
                quick: Arc::default(),
            },
        }
    }

    fn ask(&self, head: &str, body: &[u8], reply_on: bool) -> String {
        let gates = Gates {
            reply: reply_on,
            spawn: Err(SpawnOff::Config),
        };
        self.ask_gates(head, body, gates)
    }

    fn ask_gates(&self, head: &str, body: &[u8], gates: Gates) -> String {
        let context = Context {
            gates,
            ..self.context.clone()
        };
        let out = match answer(&context, head.as_bytes(), body, now_ms()) {
            Answer::Full(out) => out,
            Answer::Git(job) => job.run(&self.engine),
            Answer::Events { .. } => panic!("expected a whole response"),
        };
        String::from_utf8(out).unwrap()
    }

    fn get(&self, path: &str, headers: &str) -> String {
        self.ask(&format!("GET {path} HTTP/1.1\r\n{headers}\r\n"), b"", false)
    }

    /// Mints a code and redeems it; the device's cookie value.
    fn pair(&self, reply: bool) -> String {
        let code = lock(&self.devices).new_code(reply, now_ms()).unwrap();
        let out = self.get(
            &format!("/pair?c={code}"),
            "User-Agent: Mozilla/5.0 (Linux; Android 14) Chrome/126\r\n",
        );
        let cookie = out.split("octo_7878=").nth(1).expect(&out);
        cookie.split(';').next().unwrap().to_owned()
    }
}

impl Rig {
    /// Asks to start an agent; the whole response.
    fn start(&self, token: &str, headers: &str, gates: Gates, body: &Value) -> String {
        let body = body.to_string();
        let head = format!(
            "POST /api/spawn HTTP/1.1\r\nCookie: octo_7878={token}\r\n{headers}\
                 Content-Length: {}\r\n\r\n",
            body.len()
        );
        self.ask_gates(&head, body.as_bytes(), gates)
    }
}

impl Rig {
    /// Mints one Allow button for `pane`; its token.
    fn button(&self, pane: PaneId, since: u64) -> String {
        let acts = vec![("Allow".to_owned(), Act::Key(b'1'))];
        let minted = lock(&self.actions).mint(pane, since, acts, now_ms());
        minted.unwrap().remove(0).1
    }

    /// Presses a button, with no cookie; the status code.
    fn press(&self, token: &str, headers: &str, reply_on: bool) -> String {
        let head = format!("POST /api/act/{token} HTTP/1.1\r\n{headers}\r\n");
        self.ask(&head, b"", reply_on)[9..12].to_owned()
    }
}

/// Reads from `stream` until what has arrived contains `want`.
async fn read_until(stream: &mut (impl AsyncRead + Unpin), want: &str) -> String {
    let mut got = Vec::new();
    let read = async {
        let mut chunk = [0; 1024];
        loop {
            let n = stream.read(&mut chunk).await.unwrap();
            assert!(n > 0, "closed before {want}");
            got.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&got);
            if text.contains(want) && text.ends_with("\n\n") {
                return text.into_owned();
            }
        }
    };
    // Longer than a ping takes, on the paused clock too.
    let read = tokio::time::timeout(Duration::from_secs(30), read).await;
    read.unwrap_or_else(|_| panic!("never received {want}"))
}

/// The tail's text with the styling dropped, one line per row.
fn tail_plain(engine: &Engine, pane: PaneId, lines: usize) -> Option<String> {
    let json = tail_json(engine, pane, lines)?;
    let rows: Vec<String> = json["lines"]
        .as_array()?
        .iter()
        .map(|line| {
            line.as_array()
                .into_iter()
                .flatten()
                .filter_map(|run| run["t"].as_str())
                .collect()
        })
        .collect();
    Some(rows.join("\n"))
}
