//! The phone view: a status page served over HTTP to whoever holds the
//! session's token. It only reads, apart from the reply route. Every
//! connection closes after one response.

use std::fs::{DirBuilder, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use octo_core::{CoreError, Engine};
use octo_protocol::{ActivityKind, PaneId, PaneInfo, WebStatus, now_ms};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc, oneshot, watch};
use tokio::task::{JoinHandle, JoinSet};

/// The page a phone opens.
const PAGE: &str = include_str!("web/index.html");

/// How many lines (history included) the page shows for a pane.
const TAIL_LINES: usize = 300;

/// The longest request head that is read.
const MAX_HEAD: usize = 8 * 1024;

/// The longest request body that is read.
const MAX_BODY: usize = 4096;

/// How long a connection has to send its request and take the response.
const TIMEOUT: Duration = Duration::from_secs(5);

/// How many connections are served at once; the rest wait to be accepted.
const MAX_CONNECTIONS: usize = 16;

/// Which address the phone view listens on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebBind {
    /// A given address; the unspecified one listens everywhere.
    Ip(IpAddr),
    /// This computer's Tailscale address only.
    Tailscale,
}

/// The addresses to listen on and to show: `(listen, url host, alternative
/// host, warning)`.
type Addresses = (IpAddr, IpAddr, Option<IpAddr>, Option<String>);

fn addresses(
    bind: &WebBind,
    tailscale: Option<IpAddr>,
    lan: Option<IpAddr>,
) -> Result<Addresses, String> {
    match bind {
        WebBind::Tailscale => {
            let ip = tailscale.ok_or("no Tailscale address found; is tailscale up?")?;
            Ok((ip, ip, None, None))
        }
        WebBind::Ip(ip) if !ip.is_unspecified() => Ok((*ip, *ip, None, None)),
        WebBind::Ip(any) => match (tailscale, lan) {
            (Some(t), lan) => Ok((*any, t, lan.filter(|l| *l != t), None)),
            (None, Some(l)) => Ok((*any, l, None, None)),
            (None, None) => Ok((
                *any,
                *any,
                None,
                Some("no LAN address found; use this computer's own".to_owned()),
            )),
        },
    }
}

/// Refuses replies on a bind the local network can reach, unless allowed.
fn reply_bind(bind: &WebBind, reply: bool, allow_lan_reply: bool) -> Result<(), String> {
    let safe = match bind {
        WebBind::Tailscale => true,
        WebBind::Ip(ip) => ip.is_loopback(),
    };
    if !reply || allow_lan_reply || safe {
        return Ok(());
    }
    let shown = match bind {
        WebBind::Ip(ip) => ip.to_string(),
        WebBind::Tailscale => "tailscale".to_owned(),
    };
    Err(format!(
        "replies need bind = \"tailscale\" or a loopback address; set allow_lan_reply = true to allow {shown}"
    ))
}

/// Where and whether the phone view is served.
#[derive(Debug, Clone)]
pub struct WebConfig {
    /// Serve it as soon as the daemon starts.
    pub enabled: bool,
    pub bind: WebBind,
    /// 0 picks a free port.
    pub port: u16,
    /// Lets the page type into agents.
    pub reply: bool,
    /// Allows replies on a bind the local network can reach.
    pub allow_lan_reply: bool,
    /// The file holding the secret that requests must carry.
    pub token_path: PathBuf,
}

/// A connection asking to turn the phone view on or off.
pub(crate) struct WebRequest {
    pub(crate) enabled: bool,
    pub(crate) reply: oneshot::Sender<WebStatus>,
}

/// What a client connection uses the phone view through; the daemon's main
/// loop owns the [`WebControl`] that serves the requests.
#[derive(Clone)]
pub(crate) struct WebHandle {
    pub(crate) requests: mpsc::Sender<WebRequest>,
    pub(crate) status: watch::Receiver<WebStatus>,
}

impl WebHandle {
    /// The status after turning the page on or off, or `None` if the daemon
    /// is shutting down.
    pub(crate) async fn set(&self, enabled: bool) -> Option<WebStatus> {
        let (reply, status) = oneshot::channel();
        let request = WebRequest { enabled, reply };
        self.requests.send(request).await.ok()?;
        status.await.ok()
    }
}

/// Turns the phone view on and off, and tells subscribers where it is.
pub(crate) struct WebControl {
    config: Option<WebConfig>,
    engine: Engine,
    /// Accepts connections while the page is on; aborting it also aborts them.
    listener: Option<JoinHandle<()>>,
    status: watch::Sender<WebStatus>,
}

impl WebControl {
    /// Off, whatever the config says, until [`WebControl::set`].
    pub(crate) fn new(config: Option<WebConfig>, engine: Engine) -> Self {
        WebControl {
            config,
            engine,
            listener: None,
            status: watch::channel(WebStatus::default()).0,
        }
    }

    /// Whether the config asks for the page from the start.
    pub(crate) fn wanted_at_start(&self) -> bool {
        self.config.as_ref().is_some_and(|config| config.enabled)
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<WebStatus> {
        self.status.subscribe()
    }

    /// Starts or stops serving, and returns the status that results. Failing
    /// to start is reported in it.
    pub(crate) async fn set(&mut self, on: bool) -> WebStatus {
        let status = match (on, self.listener.is_some()) {
            (true, true) => return self.status.borrow().clone(),
            (true, false) => self.start().await.unwrap_or_else(|error| {
                tracing::warn!("cannot serve the phone view: {error}");
                WebStatus {
                    error: Some(error),
                    ..WebStatus::default()
                }
            }),
            (false, _) => {
                if let Some(task) = self.listener.take() {
                    task.abort();
                    // Awaited, so the port is closed before anyone is told.
                    let _ = task.await;
                }
                WebStatus::default()
            }
        };
        self.status.send_replace(status.clone());
        status
    }

    async fn start(&mut self) -> Result<WebStatus, String> {
        let config = self.config.as_ref().ok_or("the phone view is not set up")?;
        reply_bind(&config.bind, config.reply, config.allow_lan_reply)?;
        let token = load_or_create_token(&config.token_path)
            .map_err(|e| format!("cannot use {}: {e}", config.token_path.display()))?;
        let (listen, host, alt, error) = addresses(
            &config.bind,
            tailscale_ip(config.bind == WebBind::Tailscale),
            lan_ip(),
        )?;
        let address = SocketAddr::new(listen, config.port);
        let cannot_listen = |e: io::Error| format!("cannot listen on {address}: {e}");
        let listener = TcpListener::bind(address).await.map_err(cannot_listen)?;
        let port = listener.local_addr().map_err(cannot_listen)?.port();

        let url_for = |host| format!("http://{}/?t={token}", SocketAddr::new(host, port));
        let url = url_for(host);
        let alt_url = alt.map(url_for);
        tracing::info!(%address, port, "serving the phone view");
        self.listener = Some(tokio::spawn(accept(
            listener,
            self.engine.clone(),
            token.into(),
            config.reply,
        )));
        Ok(WebStatus {
            enabled: true,
            url: Some(url),
            alt_url,
            error,
        })
    }
}

impl Drop for WebControl {
    fn drop(&mut self) {
        if let Some(task) = self.listener.take() {
            task.abort();
        }
    }
}

async fn accept(listener: TcpListener, engine: Engine, token: Arc<str>, reply_on: bool) {
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut connections = JoinSet::new();
    loop {
        // Fails only once the semaphore is closed, which never happens.
        let Ok(permit) = Arc::clone(&permits).acquire_owned().await else {
            return;
        };
        match listener.accept().await {
            Ok((stream, _)) => {
                let engine = engine.clone();
                let token = Arc::clone(&token);
                connections.spawn(async move {
                    let _permit = permit;
                    let served = serve(stream, &engine, &token, reply_on);
                    match tokio::time::timeout(TIMEOUT, served).await {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => tracing::debug!("web connection ended: {e}"),
                        Err(_) => tracing::debug!("web connection timed out"),
                    }
                });
            }
            Err(e) => {
                tracing::warn!("web accept failed: {e}");
                // Running out of descriptors would otherwise spin here.
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        // Drops the finished ones.
        while connections.try_join_next().is_some() {}
    }
}

/// Answers the one request of a connection.
async fn serve(
    mut stream: TcpStream,
    engine: &Engine,
    token: &str,
    reply_on: bool,
) -> io::Result<()> {
    let response = match read_request(&mut stream).await? {
        Some((head, body)) => answer(engine, &head, &body, token, reply_on, now_ms()),
        None => refusal(Reject::BadRequest.code()),
    };
    stream.write_all(&response).await?;
    stream.shutdown().await
}

/// The head and the body of the request, or `None` if it is cut short or too
/// long. All that was announced is read: closing with input unread would reset
/// the connection and could lose the response.
async fn read_request(stream: &mut TcpStream) -> io::Result<Option<(Vec<u8>, Vec<u8>)>> {
    let mut head = Vec::new();
    let mut chunk = [0; 1024];
    let end = loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Ok(None);
        }
        head.extend_from_slice(&chunk[..read]);
        match head.windows(4).position(|w| w == b"\r\n\r\n") {
            Some(at) if at + 4 <= MAX_HEAD => break at + 4,
            None if head.len() <= MAX_HEAD => {}
            _ => return Ok(None),
        }
    };
    // The start of the body may have arrived with the head.
    let mut body = head.split_off(end);
    let length = parse_head(&head).map_or(0, |req| req.body_len);
    while body.len() < length {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Ok(None);
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(length);
    Ok(Some((head, body)))
}

/// The address other machines on the network reach this one at. Connecting a
/// UDP socket only picks a route: nothing is sent.
fn lan_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

/// The first address in 100.64.0.0/10 (Tailscale's range), preferring
/// interfaces named `tailscale*` (Linux) or `utun*` (macOS).
///
/// With `strict`, only those interfaces count. The range is also used by
/// carrier-grade NAT, so another interface may hold an address that other
/// customers of the provider can reach.
fn pick_tailscale<'a>(
    addrs: impl IntoIterator<Item = (&'a str, Ipv4Addr)>,
    strict: bool,
) -> Option<Ipv4Addr> {
    let mut fallback = None;
    for (name, ip) in addrs {
        let o = ip.octets();
        if o[0] != 100 || !(64..128).contains(&o[1]) {
            continue;
        }
        if name.starts_with("tailscale") || name.starts_with("utun") {
            return Some(ip);
        }
        if !strict {
            fallback.get_or_insert(ip);
        }
    }
    fallback
}

/// This machine's Tailscale address, if it has one.
fn tailscale_ip(strict: bool) -> Option<IpAddr> {
    let addrs = nix::ifaddrs::getifaddrs().ok()?;
    let found: Vec<(String, Ipv4Addr)> = addrs
        .filter_map(|a| {
            let ip = a.address?.as_sockaddr_in()?.ip();
            Some((a.interface_name, ip))
        })
        .collect();
    pick_tailscale(found.iter().map(|(n, ip)| (n.as_str(), *ip)), strict).map(IpAddr::V4)
}

/// The token saved at `path`, or a new one saved there for next time. Only its
/// owner can read the file.
fn load_or_create_token(path: &Path) -> io::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(saved) => {
            let saved = saved.trim();
            if saved.len() == 32 && saved.bytes().all(|b| b.is_ascii_hexdigit()) {
                std::fs::set_permissions(path, Permissions::from_mode(0o600))?;
                return Ok(saved.to_owned());
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut secret = [0; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut secret)?;
    let token = format!("{:032x}", u128::from_be_bytes(secret));
    if let Some(dir) = path.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    // The mode above applies only to a file that did not exist.
    file.set_permissions(Permissions::from_mode(0o600))?;
    file.write_all(token.as_bytes())?;
    Ok(token)
}

/// What a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Page,
    Status,
    Tail(PaneId),
    Reply(PaneId),
}

#[derive(Debug, PartialEq, Eq)]
struct Req {
    route: Route,
    token: Option<String>,
    /// How many bytes follow the head; 0 unless the route takes a body.
    body_len: usize,
    /// Whether it carries `X-Octo-Reply: 1`, which another site's page can't
    /// send without asking first.
    reply_header: bool,
}

/// Why a request is not served, apart from its token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reject {
    BadRequest,
    NotFound,
    Method,
}

impl Reject {
    fn code(self) -> u16 {
        match self {
            Reject::BadRequest => 400,
            Reject::NotFound => 404,
            Reject::Method => 405,
        }
    }
}

/// Reads the request line and the few headers that matter.
fn parse_head(head: &[u8]) -> Result<Req, Reject> {
    let end = head.iter().position(|&b| b == b'\n');
    let end = end.ok_or(Reject::BadRequest)?;
    let line = std::str::from_utf8(&head[..end]).map_err(|_| Reject::BadRequest)?;
    let mut words = line.trim_end_matches('\r').split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (words.next(), words.next(), words.next(), words.next())
    else {
        return Err(Reject::BadRequest);
    };
    if !version.starts_with("HTTP/1.") {
        return Err(Reject::BadRequest);
    }
    if method != "GET" && method != "POST" {
        return Err(Reject::Method);
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let route = match path {
        "/" => Route::Page,
        "/api/status" => Route::Status,
        _ => pane_route(path).ok_or(Reject::NotFound)?,
    };
    if (method == "POST") != matches!(route, Route::Reply(_)) {
        return Err(Reject::Method);
    }
    let token = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("t="))
        .map(str::to_owned);

    let mut length = None;
    let mut reply_header = false;
    for line in head[end + 1..].split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            break;
        }
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        let (name, value) = (&line[..colon], line[colon + 1..].trim_ascii());
        if name.eq_ignore_ascii_case(b"content-length") {
            length = Some(value);
        } else if name.eq_ignore_ascii_case(b"x-octo-reply") {
            reply_header = value == b"1";
        }
    }
    let body_len = if method == "POST" {
        length
            .and_then(|value| std::str::from_utf8(value).ok())
            .and_then(|value| value.parse().ok())
            .filter(|&length| length <= MAX_BODY)
            .ok_or(Reject::BadRequest)?
    } else {
        0
    };
    Ok(Req {
        route,
        token,
        body_len,
        reply_header,
    })
}

/// The route of a path under `/api/panes/`.
fn pane_route(path: &str) -> Option<Route> {
    let (id, what) = path.strip_prefix("/api/panes/")?.split_once('/')?;
    let id = id.parse().ok()?;
    match what {
        "tail" => Some(Route::Tail(id)),
        "reply" => Some(Route::Reply(id)),
        _ => None,
    }
}

/// Compares in a time that depends only on the lengths, so a response's delay
/// says nothing about how much of a guess was right.
fn token_ok(given: &str, want: &str) -> bool {
    if want.is_empty() || given.len() != want.len() {
        return false;
    }
    let differing = given
        .bytes()
        .zip(want.bytes())
        .fold(0, |acc, (a, b)| acc | (a ^ b));
    std::hint::black_box(differing) == 0
}

/// The workspaces and panes as the page shows them.
fn status_json(engine: &Engine, reply_on: bool, now_ms: u64) -> Value {
    let workspaces: Vec<Value> = engine
        .workspaces()
        .iter()
        .map(|ws| json!({ "id": ws.id.0, "name": ws.name }))
        .collect();
    let panes: Vec<Value> = engine
        .panes()
        .iter()
        .map(|pane| pane_json(pane, now_ms))
        .collect();
    json!({ "workspaces": workspaces, "panes": panes, "reply": reply_on })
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
    let activity_kind = pane.activity.as_ref().map(|a| match a.kind {
        ActivityKind::Tool => "tool",
        ActivityKind::Permission => "permission",
        ActivityKind::TurnDone => "turn_done",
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
    })
}

/// The last `lines` lines of the pane's history and screen, or `None` without
/// such a pane.
fn tail_text(engine: &Engine, pane: PaneId, lines: usize) -> Option<String> {
    let text = engine.capture(pane, true)?;
    let all: Vec<&str> = text.lines().collect();
    Some(all[all.len().saturating_sub(lines)..].join("\n"))
}

/// What the page sends to the reply route: the `state_since` it showed, and
/// either a line of text or a key.
#[derive(Deserialize)]
struct Answer {
    since: u64,
    text: Option<String>,
    key: Option<String>,
}

/// Passes an answer on to the pane, unless it has moved on since the page
/// looked.
fn reply_to(engine: &Engine, pane: PaneId, body: &[u8]) -> Vec<u8> {
    let Ok(answer) = serde_json::from_slice::<Answer>(body) else {
        return refusal(400);
    };
    let sent = match (answer.text, answer.key.as_deref()) {
        (Some(text), None) => match engine.panes().iter().find(|info| info.id == pane) {
            Some(info) if info.state_since != answer.since => Err(CoreError::Stale),
            Some(_) => engine.queue(pane, text),
            None => Err(CoreError::NoSuchPane(pane)),
        },
        (None, Some(key)) => {
            let key = match key {
                "1" => b'1',
                "2" => b'2',
                "3" => b'3',
                "deny" => 0x1b,
                _ => return refusal(400),
            };
            engine.answer_prompt(pane, answer.since, key)
        }
        _ => return refusal(400),
    };
    match sent {
        Ok(()) => refusal(204),
        Err(CoreError::NoSuchPane(_)) => refusal(404),
        Err(CoreError::Stale) => refusal(409),
        Err(CoreError::Queue(why)) => response(422, "text/plain; charset=utf-8", why.as_bytes()),
        Err(e) => response(422, "text/plain; charset=utf-8", e.to_string().as_bytes()),
    }
}

/// A whole response, after which the connection is closed.
fn response(code: u16, ctype: &str, body: &[u8]) -> Vec<u8> {
    let reason = match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        422 => "Unprocessable Content",
        _ => "Error",
    };
    let mut out = format!(
        "HTTP/1.1 {code} {reason}\r\n\
         Content-Type: {ctype}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Connection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

/// The response to the request starting with `head`, from someone who must
/// know `token`.
fn answer(
    engine: &Engine,
    head: &[u8],
    body: &[u8],
    token: &str,
    reply_on: bool,
    now_ms: u64,
) -> Vec<u8> {
    let req = match parse_head(head) {
        Ok(req) => req,
        Err(reject) => return refusal(reject.code()),
    };
    if !req.token.is_some_and(|given| token_ok(&given, token)) {
        return refusal(403);
    }
    match req.route {
        Route::Page => response(200, "text/html; charset=utf-8", PAGE.as_bytes()),
        Route::Status => {
            let body = status_json(engine, reply_on, now_ms).to_string();
            response(200, "application/json", body.as_bytes())
        }
        Route::Tail(pane) => match tail_text(engine, pane, TAIL_LINES) {
            Some(text) => response(200, "text/plain; charset=utf-8", text.as_bytes()),
            None => refusal(404),
        },
        Route::Reply(_) if !reply_on => refusal(404),
        Route::Reply(_) if !req.reply_header => refusal(403),
        Route::Reply(pane) => reply_to(engine, pane, body),
    }
}

/// A response that carries only its status code.
fn refusal(code: u16) -> Vec<u8> {
    response(code, "text/plain", b"")
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use octo_core::EngineConfig;
    use octo_protocol::SpawnRequest;

    use super::*;

    #[test]
    fn reply_bind_allows_only_safe_binds() {
        let ip = |s: &str| WebBind::Ip(s.parse().unwrap());
        for lan in ["0.0.0.0", "192.168.1.5", "100.64.0.1"] {
            let err = reply_bind(&ip(lan), true, false).unwrap_err();
            assert!(
                err.contains("allow_lan_reply") && err.contains(lan),
                "{err}"
            );
        }
        assert!(reply_bind(&WebBind::Tailscale, true, false).is_ok());
        assert!(reply_bind(&ip("127.0.0.1"), true, false).is_ok());
        assert!(reply_bind(&ip("::1"), true, false).is_ok());
        assert!(reply_bind(&ip("0.0.0.0"), false, false).is_ok());
        assert!(reply_bind(&ip("0.0.0.0"), true, true).is_ok());
    }

    #[test]
    fn addresses_for_the_unspecified_bind() {
        let any = WebBind::Ip(Ipv4Addr::UNSPECIFIED.into());
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let (listen, host, alt, warn) =
            addresses(&any, Some(ip("100.64.0.1")), Some(ip("192.168.1.5"))).unwrap();
        assert_eq!(listen, ip("0.0.0.0"));
        assert_eq!(
            (host, alt, warn),
            (ip("100.64.0.1"), Some(ip("192.168.1.5")), None)
        );
        let (_, host, alt, _) = addresses(&any, None, Some(ip("192.168.1.5"))).unwrap();
        assert_eq!((host, alt), (ip("192.168.1.5"), None));
        let (_, host, alt, warn) = addresses(&any, None, None).unwrap();
        assert_eq!((host, alt), (ip("0.0.0.0"), None));
        assert!(warn.is_some());
    }

    #[test]
    fn addresses_drop_an_alternative_equal_to_tailscale() {
        let any = WebBind::Ip(Ipv4Addr::UNSPECIFIED.into());
        let t = "100.64.0.1".parse::<IpAddr>().unwrap();
        let (_, host, alt, _) = addresses(&any, Some(t), Some(t)).unwrap();
        assert_eq!((host, alt), (t, None));
    }

    #[test]
    fn addresses_for_an_explicit_ip_and_tailscale_bind() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let lo = WebBind::Ip(ip("127.0.0.1"));
        let got = addresses(&lo, Some(ip("100.64.0.1")), Some(ip("192.168.1.5"))).unwrap();
        assert_eq!(got, (ip("127.0.0.1"), ip("127.0.0.1"), None, None));
        let got = addresses(
            &WebBind::Tailscale,
            Some(ip("100.64.0.1")),
            Some(ip("192.168.1.5")),
        );
        assert_eq!(got, Ok((ip("100.64.0.1"), ip("100.64.0.1"), None, None)));
        let err = addresses(&WebBind::Tailscale, None, Some(ip("192.168.1.5"))).unwrap_err();
        assert_eq!(err, "no Tailscale address found; is tailscale up?");
    }

    #[test]
    fn pick_tailscale_prefers_the_tailscale_interface() {
        let ip = |a, b| Ipv4Addr::new(100, a, 0, b);
        let got = pick_tailscale([("eth0", ip(70, 1)), ("tailscale0", ip(80, 2))], false);
        assert_eq!(got, Some(ip(80, 2)));
        let got = pick_tailscale([("eth0", ip(70, 1))], false);
        assert_eq!(got, Some(ip(70, 1)));
        // A strict pick never takes an address from another interface.
        assert_eq!(pick_tailscale([("eth0", ip(70, 1))], true), None);
        let got = pick_tailscale([("eth0", ip(70, 1)), ("utun3", ip(80, 2))], true);
        assert_eq!(got, Some(ip(80, 2)));
    }

    #[test]
    fn pick_tailscale_ignores_other_ranges() {
        let got = pick_tailscale(
            [
                ("tailscale0", Ipv4Addr::new(100, 128, 0, 1)),
                ("eth0", Ipv4Addr::new(192, 168, 1, 5)),
            ],
            false,
        );
        assert_eq!(got, None);
        assert_eq!(pick_tailscale([], false), None);
    }

    fn req(line: &str) -> Result<Req, Reject> {
        parse_head(format!("{line}\r\nHost: x\r\n\r\n").as_bytes())
    }

    #[test]
    fn parses_the_three_routes() {
        let page = req("GET /?t=abc HTTP/1.1").unwrap();
        assert_eq!(page.route, Route::Page);
        assert_eq!(page.token.as_deref(), Some("abc"));
        let status = req("GET /api/status?x=1&t=abc HTTP/1.0").unwrap();
        assert_eq!(status.route, Route::Status);
        assert_eq!(status.token.as_deref(), Some("abc"));
        let tail = req("GET /api/panes/7/tail HTTP/1.1").unwrap();
        assert_eq!(tail.route, Route::Tail(PaneId(7)));
        assert_eq!(tail.token, None);
    }

    #[test]
    fn parses_the_reply_request() {
        let post = |headers: &str| {
            let head = format!("POST /api/panes/7/reply?t=abc HTTP/1.1\r\n{headers}\r\n");
            parse_head(head.as_bytes())
        };
        let full = post("Content-Length: 12\r\nX-Octo-Reply: 1\r\n").unwrap();
        assert_eq!(full.route, Route::Reply(PaneId(7)));
        assert_eq!(full.token.as_deref(), Some("abc"));
        assert_eq!((full.body_len, full.reply_header), (12, true));
        let bare = post("content-length:4096\r\n").unwrap();
        assert_eq!((bare.body_len, bare.reply_header), (MAX_BODY, false));

        assert_eq!(post(""), Err(Reject::BadRequest));
        assert_eq!(post("Content-Length: 4097\r\n"), Err(Reject::BadRequest));
        assert_eq!(post("Content-Length: -1\r\n"), Err(Reject::BadRequest));
        let get = req("GET /api/panes/7/reply HTTP/1.1");
        assert_eq!(get, Err(Reject::Method));
    }

    #[test]
    fn refuses_what_it_does_not_serve() {
        assert_eq!(req("POST /?t=abc HTTP/1.1"), Err(Reject::Method));
        assert_eq!(req("GET /nope HTTP/1.1"), Err(Reject::NotFound));
        assert_eq!(req("GET /api/panes/x/tail HTTP/1.1"), Err(Reject::NotFound));
        assert_eq!(req("GET / SPDY/3"), Err(Reject::BadRequest));
        assert_eq!(req("GET /"), Err(Reject::BadRequest));
        assert_eq!(parse_head(b"GET / HTTP/1.1"), Err(Reject::BadRequest));
        assert_eq!(parse_head(b"\xff\xfe\n"), Err(Reject::BadRequest));
    }

    #[test]
    fn token_must_match_exactly() {
        assert!(token_ok("abc", "abc"));
        assert!(!token_ok("abd", "abc"));
        assert!(!token_ok("ab", "abc"));
        assert!(!token_ok("abcd", "abc"));
        assert!(!token_ok("", ""));
    }

    #[test]
    fn responses_are_not_cached_and_close() {
        let text = String::from_utf8(response(403, "text/plain", b"no")).unwrap();
        assert!(text.starts_with("HTTP/1.1 403 Forbidden\r\n"));
        assert!(text.contains("Content-Length: 2\r\n"));
        assert!(text.contains("Cache-Control: no-store\r\n"));
        assert!(text.contains("Connection: close\r\n"));
        assert!(text.ends_with("\r\n\r\nno"));
    }

    fn control(dir: &Path, port: u16) -> WebControl {
        let config = WebConfig {
            enabled: false,
            bind: WebBind::Ip(Ipv4Addr::LOCALHOST.into()),
            port,
            reply: false,
            allow_lan_reply: false,
            token_path: dir.join("state/web-token"),
        };
        WebControl::new(Some(config), Engine::new(EngineConfig::default()))
    }

    /// The `host:port` and the token of an advertised URL.
    fn split_url(url: &str) -> (&str, &str) {
        url.strip_prefix("http://")
            .and_then(|rest| rest.split_once("/?t="))
            .unwrap()
    }

    async fn exchange(address: &str, request: &[u8]) -> String {
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream.write_all(request).await.unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).await.unwrap();
        reply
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

        let (address, token) = split_url(status.url.as_deref().unwrap());
        assert!(!address.ends_with(":0"));
        let request = format!("GET /api/status?t={token} HTTP/1.1\r\nHost: x\r\n\r\n");
        let reply = exchange(address, request.as_bytes()).await;
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");

        assert_eq!(web.set(false).await, WebStatus::default());
        refused(address).await;
    }

    #[tokio::test]
    async fn refuses_an_endless_head() {
        let dir = tempfile::tempdir().unwrap();
        let mut web = control(dir.path(), 0);
        let status = web.set(true).await;
        let (address, _) = split_url(status.url.as_deref().unwrap());
        let reply = exchange(address, &[b'a'; MAX_HEAD + 1]).await;
        assert!(reply.starts_with("HTTP/1.1 400"), "{reply}");
    }

    #[tokio::test]
    async fn waits_for_the_whole_body() {
        let dir = tempfile::tempdir().unwrap();
        let mut web = control(dir.path(), 0);
        let status = web.set(true).await;
        let (address, token) = split_url(status.url.as_deref().unwrap());
        let head =
            format!("POST /api/panes/1/reply?t={token} HTTP/1.1\r\nContent-Length: 4\r\n\r\n");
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
            token_path: dir.path().join("state/web-token"),
        };
        let mut web = WebControl::new(Some(config), Engine::new(EngineConfig::default()));
        let status = web.set(true).await;
        assert!(!status.enabled);
        assert_eq!(status.url, None);
        assert!(status.error.unwrap().contains("allow_lan_reply"));
    }

    #[test]
    fn the_token_is_kept_and_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state/web-token");
        let token = load_or_create_token(&path).unwrap();
        assert_eq!(token.len(), 32);
        assert_eq!(load_or_create_token(&path).unwrap(), token);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        std::fs::write(&path, "guessable").unwrap();
        assert_ne!(load_or_create_token(&path).unwrap(), "guessable");
    }

    #[test]
    fn serves_the_page_only_with_the_token() {
        let engine = Engine::new(EngineConfig::default());
        let get = |line: &str| {
            let head = format!("{line}\r\n\r\n");
            String::from_utf8(answer(&engine, head.as_bytes(), b"", "secret", false, 0)).unwrap()
        };
        let page = get("GET /?t=secret HTTP/1.1");
        assert!(page.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(page.contains("Content-Type: text/html"));
        assert!(page.ends_with(PAGE));
        assert!(get("GET / HTTP/1.1").starts_with("HTTP/1.1 403"));
        assert!(get("GET /?t=guess HTTP/1.1").starts_with("HTTP/1.1 403"));
        assert!(get("GET /api/panes/9/tail?t=secret HTTP/1.1").starts_with("HTTP/1.1 404"));
    }

    #[tokio::test]
    async fn the_reply_route_checks_before_it_types() {
        let engine = Engine::new(EngineConfig::default());
        let id = engine
            .spawn(SpawnRequest {
                command: vec!["sh".into(), "-c".into(), "sleep 30".into()],
                ..SpawnRequest::profile("test")
            })
            .unwrap();
        let since = engine.panes()[0].state_since;
        let send = |pane: PaneId, on: bool, header: &str, body: &str| {
            let head = format!(
                "POST /api/panes/{pane}/reply?t=secret HTTP/1.1\r\n\
                 Content-Length: {}\r\n{header}\r\n",
                body.len()
            );
            let out = answer(&engine, head.as_bytes(), body.as_bytes(), "secret", on, 0);
            String::from_utf8(out).unwrap()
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

    #[test]
    fn page_never_parses_text_as_markup() {
        for sink in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "document.write",
        ] {
            assert!(!PAGE.contains(sink), "the page uses {sink}");
        }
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
        while !tail_text(&engine, id, 300).is_some_and(|t| t.ends_with("\n200")) {
            assert!(Instant::now() < until, "no output from the pane");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // Line 1 scrolled off the screen long ago but is still in the tail.
        assert!(tail_text(&engine, id, 300).unwrap().starts_with("1\n2\n"));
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
        while !tail_text(&engine, id, 30).is_some_and(|t| t.contains("three")) {
            assert!(Instant::now() < until, "no output from the pane");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        assert_eq!(tail_text(&engine, id, 2).as_deref(), Some("two\nthree"));
        assert_eq!(tail_text(&engine, PaneId(999), 2), None);

        let since = engine.panes()[0].state_since;
        let status = status_json(&engine, false, since + 5_000);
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
}
