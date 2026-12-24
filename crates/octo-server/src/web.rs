//! The phone view: a status page served over HTTP to the devices paired with
//! the session. It only reads, apart from the reply and spawn routes. Every
//! connection closes after one response, except an event stream.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use octo_core::term::Color;
use octo_core::{CoreError, Engine, Menu};
use octo_protocol::{
    ActivityKind, ClientMsg, PaneId, PaneInfo, SpawnRequest, TokenUsage, WebPairCode, WebStatus,
    WorkspaceId, now_ms,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch};
use tokio::task::{JoinHandle, JoinSet};

pub(crate) mod actions;
mod devices;

use actions::{Act, Actions};
use devices::Devices;

/// The page a phone opens.
const PAGE: &str = include_str!("web/index.html");

/// How many lines (history included) the page shows for a pane.
const TAIL_LINES: usize = 300;

/// The most diff text the page is sent; more is cut and flagged.
const WEB_DIFF_BYTES: usize = 256 * 1024;

/// The longest request head that is read.
const MAX_HEAD: usize = 8 * 1024;

/// The longest request body that is read.
const MAX_BODY: usize = 4096;

/// How long a connection has to send its request and take the response.
const TIMEOUT: Duration = Duration::from_secs(5);

/// How many connections are served at once; the rest wait to be accepted.
const MAX_CONNECTIONS: usize = 16;

/// How long a stream waits after an engine event, so a burst is one update.
const EVENT_DEBOUNCE: Duration = Duration::from_millis(250);

/// How often a stream rebuilds the status without an event: not everything
/// in it is announced.
const EVENT_REFRESH: Duration = Duration::from_secs(5);

/// How often a stream writes a comment, so a dead connection is noticed.
const EVENT_PING: Duration = Duration::from_secs(15);

/// How many event streams are open at once; they don't count as connections.
const MAX_STREAMS: usize = 4;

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
    /// Lets the page start agents; only with `reply`.
    pub spawn: bool,
    /// One-tap replies the page offers where it may reply.
    pub quick_replies: Vec<String>,
    /// The file the paired devices are saved in.
    pub devices_path: PathBuf,
}

/// What the config lets a paired device do besides reading.
#[derive(Debug, Clone, Copy)]
struct Gates {
    /// Type into agents.
    reply: bool,
    /// Start agents, or why not.
    spawn: Result<(), SpawnOff>,
}

/// Why the page can't start agents, so it can say what to change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpawnOff {
    /// `[web] spawn` or `[web] reply` is off.
    Config,
    /// This device was paired read-only.
    Device,
}

impl SpawnOff {
    fn as_str(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::Device => "device",
        }
    }
}

/// What a connection asks of the phone view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WebOp {
    /// Turn the page on or off.
    Set(bool),
    /// Mint a pairing code; the device that redeems it may reply if `true`.
    Pair(bool),
    /// Drop the pending code.
    CancelPair,
    /// Revoke one device, or all of them for `None`.
    Revoke(Option<String>),
}

impl WebOp {
    /// The operation a client message asks for, if it is about the phone view.
    pub(crate) fn from_msg(msg: &ClientMsg) -> Option<WebOp> {
        match msg {
            ClientMsg::SetWeb { enabled } => Some(WebOp::Set(*enabled)),
            ClientMsg::WebPair { reply } => Some(WebOp::Pair(*reply)),
            ClientMsg::WebCancelPair => Some(WebOp::CancelPair),
            ClientMsg::WebRevoke { id } => Some(WebOp::Revoke(id.clone())),
            _ => None,
        }
    }
}

/// A connection asking something of the phone view.
pub(crate) struct WebRequest {
    pub(crate) op: WebOp,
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
    /// The status after `op`, or `None` if the daemon is shutting down.
    pub(crate) async fn request(&self, op: WebOp) -> Option<WebStatus> {
        let (reply, status) = oneshot::channel();
        let request = WebRequest { op, reply };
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
    /// The working buttons of pushed notifications.
    actions: Arc<Mutex<Actions>>,
    /// The paired devices while the page is on.
    devices: Option<Arc<Mutex<Devices>>>,
    /// The address (and the other one) of the page while it is on.
    base_urls: Option<(String, Option<String>)>,
    status: Arc<watch::Sender<WebStatus>>,
}

impl WebControl {
    /// Off, whatever the config says, until [`WebControl::set`].
    pub(crate) fn new(
        config: Option<WebConfig>,
        engine: Engine,
        actions: Arc<Mutex<Actions>>,
    ) -> Self {
        WebControl {
            config,
            engine,
            actions,
            listener: None,
            devices: None,
            base_urls: None,
            status: Arc::new(watch::channel(WebStatus::default()).0),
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
                self.devices = None;
                self.base_urls = None;
                if let Some(task) = self.listener.take() {
                    task.abort();
                    // Awaited, so the port is closed before anyone is told.
                    let _ = task.await;
                }
                lock(&self.actions).clear();
                WebStatus::default()
            }
        };
        self.status.send_replace(status.clone());
        status
    }

    /// Carries out `op` and returns the status that results.
    pub(crate) async fn apply(&mut self, op: WebOp) -> WebStatus {
        let op = match op {
            WebOp::Set(on) => return self.set(on).await,
            op => op,
        };
        let (Some(devices), Some((url, alt_url))) = (&self.devices, &self.base_urls) else {
            // Off: there is nothing to pair with or revoke.
            return self.status.borrow().clone();
        };
        let mut devices = lock(devices);
        match op {
            WebOp::Set(_) => {}
            WebOp::Pair(reply) => {
                let now = now_ms();
                match devices.new_code(reply, now) {
                    Ok(code) => {
                        let pair = WebPairCode {
                            url: format!("{url}pair?c={code}"),
                            alt_url: alt_url.as_ref().map(|alt| format!("{alt}pair?c={code}")),
                            reply,
                            expires_ms: devices.pending(now).map_or(now, |(_, _, at)| at),
                        };
                        self.status.send_modify(|s| s.pair = Some(pair));
                    }
                    Err(e) => tracing::warn!("cannot make a pairing code: {e}"),
                }
            }
            WebOp::CancelPair => {
                devices.cancel_code();
                self.status.send_modify(|s| s.pair = None);
            }
            WebOp::Revoke(id) => {
                if let Err(e) = devices.revoke(id.as_deref()) {
                    tracing::warn!("cannot save the paired devices: {e}");
                }
                let listed = devices.listed();
                self.status.send_modify(|s| s.devices = listed);
            }
        }
        self.status.borrow().clone()
    }

    async fn start(&mut self) -> Result<WebStatus, String> {
        let config = self.config.as_ref().ok_or("the phone view is not set up")?;
        reply_bind(&config.bind, config.reply, config.allow_lan_reply)?;
        let devices = Devices::load(&config.devices_path, now_ms())
            .map_err(|e| format!("cannot use {}: {e}", config.devices_path.display()))?;
        let (listen, host, alt, error) = addresses(
            &config.bind,
            tailscale_ip(config.bind == WebBind::Tailscale),
            lan_ip(),
        )?;
        let address = SocketAddr::new(listen, config.port);
        let cannot_listen = |e: io::Error| format!("cannot listen on {address}: {e}");
        let listener = TcpListener::bind(address).await.map_err(cannot_listen)?;
        let port = listener.local_addr().map_err(cannot_listen)?.port();

        let url_for = |host| format!("http://{}/", SocketAddr::new(host, port));
        let url = url_for(host);
        let alt_url = alt.map(url_for);
        self.base_urls = Some((url.clone(), alt_url.clone()));
        tracing::info!(%address, port, "serving the phone view");
        let listed = devices.listed();
        let devices = Arc::new(Mutex::new(devices));
        self.devices = Some(Arc::clone(&devices));
        self.listener = Some(tokio::spawn(accept(
            listener,
            self.engine.clone(),
            devices,
            Arc::clone(&self.actions),
            Arc::clone(&self.status),
            port,
            Gates {
                reply: config.reply,
                spawn: if config.reply && config.spawn {
                    Ok(())
                } else {
                    Err(SpawnOff::Config)
                },
            },
            config.quick_replies.as_slice().into(),
        )));
        Ok(WebStatus {
            enabled: true,
            url: Some(url),
            alt_url,
            error,
            pair: None,
            devices: listed,
            reply: config.reply,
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

/// Locks `m`, whether or not a thread panicked holding it: the data is a
/// plain list that stays valid.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[allow(clippy::too_many_arguments)]
async fn accept(
    listener: TcpListener,
    engine: Engine,
    devices: Arc<Mutex<Devices>>,
    actions: Arc<Mutex<Actions>>,
    status: Arc<watch::Sender<WebStatus>>,
    port: u16,
    gates: Gates,
    quick: Arc<[String]>,
) {
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let streams = Arc::new(Semaphore::new(MAX_STREAMS));
    let mut connections = JoinSet::new();
    loop {
        // Fails only once the semaphore is closed, which never happens.
        let Ok(permit) = Arc::clone(&permits).acquire_owned().await else {
            return;
        };
        match listener.accept().await {
            Ok((stream, _)) => {
                let engine = engine.clone();
                let devices = Arc::clone(&devices);
                let actions = Arc::clone(&actions);
                let status = Arc::clone(&status);
                let streams = Arc::clone(&streams);
                let quick = Arc::clone(&quick);
                connections.spawn(async move {
                    let served = serve(
                        stream, permit, streams, &engine, &devices, &actions, &status, port, gates,
                        &quick,
                    );
                    if let Err(e) = served.await {
                        tracing::debug!("web connection ended: {e}");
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

/// Answers the one request of a connection. A whole response has to be done
/// within [`TIMEOUT`]; an event stream gives up its connection `permit` for
/// one of `streams` and stays open.
#[allow(clippy::too_many_arguments)]
async fn serve(
    mut stream: TcpStream,
    permit: OwnedSemaphorePermit,
    streams: Arc<Semaphore>,
    engine: &Engine,
    devices: &Mutex<Devices>,
    actions: &Mutex<Actions>,
    status: &watch::Sender<WebStatus>,
    port: u16,
    gates: Gates,
    quick: &[String],
) -> io::Result<()> {
    let answering = async {
        let response = match read_request(&mut stream).await? {
            Some((head, body)) => {
                let answered = answer(
                    engine,
                    &head,
                    &body,
                    devices,
                    actions,
                    status,
                    port,
                    gates,
                    quick,
                    now_ms(),
                );
                match answered {
                    Answer::Full(response) => response,
                    Answer::Git(job) => {
                        let engine = engine.clone();
                        // Goes on if the phone gives up or time runs out.
                        tokio::task::spawn_blocking(move || job.run(&engine))
                            .await
                            .unwrap_or_else(|_| refusal(500))
                    }
                    Answer::Events { cookie, gates } => match streams.try_acquire_owned() {
                        Ok(slot) => return Ok(Some((slot, cookie, gates))),
                        Err(_) => refusal(503),
                    },
                }
            }
            None => refusal(Reject::BadRequest.code()),
        };
        stream.write_all(&response).await?;
        stream.shutdown().await?;
        Ok::<_, io::Error>(None)
    };
    let events = tokio::time::timeout(TIMEOUT, answering)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out"))??;
    let Some((_slot, cookie, gates)) = events else {
        return Ok(());
    };
    drop(permit);
    tokio::time::timeout(TIMEOUT, stream.write_all(&events_head()))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out"))??;
    stream_events(stream, engine, devices, &cookie, gates, quick).await
}

/// Sends the status over `stream` whenever it changes, until the phone hangs
/// up, its device is revoked or the engine is gone.
async fn stream_events<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    engine: &Engine,
    devices: &Mutex<Devices>,
    cookie: &str,
    gates: Gates,
    quick: &[String],
) -> io::Result<()> {
    let (mut input, mut output) = tokio::io::split(stream);
    // Before the first snapshot, so no change falls between the two.
    let mut events = engine.subscribe();
    let start = tokio::time::Instant::now();
    let mut refresh = tokio::time::interval_at(start + EVENT_REFRESH, EVENT_REFRESH);
    let mut ping = tokio::time::interval_at(start + EVENT_PING, EVENT_PING);
    let mut sent = String::new();
    let mut pinging = false;
    let mut chunk = [0; 256];
    loop {
        if lock(devices).check(cookie, now_ms()).is_none() {
            return Ok(());
        }
        let frame = if pinging {
            Some(b": ping\n\n".to_vec())
        } else {
            let body = status_json(engine, gates.reply, gates.spawn, quick, now_ms()).to_string();
            (body != sent).then(|| {
                sent = body;
                event_frame(&sent)
            })
        };
        if let Some(frame) = frame {
            let write = async {
                output.write_all(&frame).await?;
                output.flush().await
            };
            // A phone that stopped reading must not hold its place.
            tokio::time::timeout(TIMEOUT, write)
                .await
                .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
        }
        pinging = loop {
            tokio::select! {
                event = events.recv() => match event {
                    Ok(_) | Err(RecvError::Lagged(_)) => {
                        tokio::time::sleep(EVENT_DEBOUNCE).await;
                        // The rebuild covers whatever piled up meanwhile.
                        events = events.resubscribe();
                        break false;
                    }
                    Err(RecvError::Closed) => return Ok(()),
                },
                _ = refresh.tick() => break false,
                _ = ping.tick() => break true,
                // Hanging up frees the stream's place at once.
                read = input.read(&mut chunk) => {
                    if read? == 0 {
                        return Ok(());
                    }
                }
            }
        };
    }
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
    let length = parse_head(&head, 0).map_or(0, |req| req.body_len);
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

/// What a request asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Route {
    Page,
    /// `/pair?c=<code>`: trades a pairing code for a cookie.
    Pair,
    Status,
    /// The status, pushed as Server-Sent Events.
    Events,
    Tail(PaneId),
    Diff(PaneId),
    Reply(PaneId),
    /// Closes a pane.
    Close(PaneId),
    /// Starts an agent.
    Spawn,
    /// `/api/act/<token>`: a button of a push notification.
    Act(String),
}

#[derive(Debug, PartialEq, Eq)]
struct Req {
    route: Route,
    /// The pairing code in `?c=`.
    code: Option<String>,
    /// The value of this session's `octo_<port>` cookie.
    cookie: Option<String>,
    /// The `User-Agent`, cut to 200 characters.
    user_agent: String,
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
fn parse_head(head: &[u8], port: u16) -> Result<Req, Reject> {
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
        "/pair" => Route::Pair,
        "/api/status" => Route::Status,
        "/api/events" => Route::Events,
        "/api/spawn" => Route::Spawn,
        _ => act_route(path)
            .or_else(|| pane_route(path))
            .ok_or(Reject::NotFound)?,
    };
    if (method == "POST")
        != matches!(
            route,
            Route::Reply(_) | Route::Close(_) | Route::Spawn | Route::Act(_)
        )
    {
        return Err(Reject::Method);
    }
    let code = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("c="))
        .map(str::to_owned);
    let cookie_name = format!("octo_{port}");
    let mut cookie = None;
    let mut user_agent = String::new();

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
        } else if name.eq_ignore_ascii_case(b"cookie") {
            let value = String::from_utf8_lossy(value);
            cookie = cookie.or_else(|| {
                value.split(';').find_map(|pair| {
                    let (key, val) = pair.split_once('=')?;
                    (key.trim() == cookie_name).then(|| val.trim().to_owned())
                })
            });
        } else if name.eq_ignore_ascii_case(b"user-agent") {
            user_agent = String::from_utf8_lossy(value).chars().take(200).collect();
        }
    }
    let announced = |value: &[u8]| std::str::from_utf8(value).ok()?.parse::<usize>().ok();
    let body_len = match route {
        Route::Reply(_) | Route::Close(_) | Route::Spawn => length
            .and_then(announced)
            .filter(|&length| length <= MAX_BODY)
            .ok_or(Reject::BadRequest)?,
        // A button says all it has to in its path.
        Route::Act(_) if length.is_some_and(|value| announced(value) != Some(0)) => {
            return Err(Reject::BadRequest);
        }
        _ => 0,
    };
    Ok(Req {
        route,
        code,
        cookie,
        user_agent,
        body_len,
        reply_header,
    })
}

/// The route of a path under `/api/act/`.
fn act_route(path: &str) -> Option<Route> {
    let token = path.strip_prefix("/api/act/")?;
    (!token.is_empty() && !token.contains('/')).then(|| Route::Act(token.to_owned()))
}

/// The route of a path under `/api/panes/`.
fn pane_route(path: &str) -> Option<Route> {
    let (id, what) = path.strip_prefix("/api/panes/")?.split_once('/')?;
    let id = id.parse().ok()?;
    match what {
        "tail" => Some(Route::Tail(id)),
        "diff" => Some(Route::Diff(id)),
        "reply" => Some(Route::Reply(id)),
        "close" => Some(Route::Close(id)),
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
fn status_json(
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
fn context_json(usage: Option<&TokenUsage>) -> Value {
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
fn tail_json(engine: &Engine, pane: PaneId, lines: usize) -> Option<Value> {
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

/// A pane's worktree changes as `{"text","truncated"}`, cut at
/// [`WEB_DIFF_BYTES`] on a character boundary. 404 for an unknown pane, 422
/// with the reason when there is no diff to show.
fn diff_json(engine: &Engine, pane: PaneId) -> Vec<u8> {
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

/// A whole response, after which the connection is closed. `extra_headers`
/// is zero or more complete header lines, each ending in `\r\n`.
fn response(code: u16, ctype: &str, extra_headers: &str, body: &[u8]) -> Vec<u8> {
    let reason = match code {
        200 => "OK",
        204 => "No Content",
        303 => "See Other",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        422 => "Unprocessable Content",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let mut out = format!(
        "HTTP/1.1 {code} {reason}\r\n\
         Content-Type: {ctype}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\n\
         {extra_headers}\
         Connection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

/// The head of an event stream, with the delay before a phone reconnects.
fn events_head() -> Vec<u8> {
    b"HTTP/1.1 200 OK\r\n\
      Content-Type: text/event-stream\r\n\
      Cache-Control: no-store\r\n\
      Referrer-Policy: no-referrer\r\n\
      X-Content-Type-Options: nosniff\r\n\
      X-Accel-Buffering: no\r\n\
      Connection: keep-alive\r\n\r\n\
      retry: 3000\n\n"
        .to_vec()
}

/// One event carrying `json`, which must be on a single line.
fn event_frame(json: &str) -> Vec<u8> {
    debug_assert!(!json.contains('\n'), "an event's data must be one line");
    format!("data: {json}\n\n").into_bytes()
}

/// The page shown to a phone whose code is used up or expired.
const NOT_PAIRED: &str = "<!doctype html><meta charset=utf-8>\
<meta name=viewport content=\"width=device-width,initial-scale=1\">\
<title>octo</title><p>This code has expired or was already used. \
Scan the QR code in octo again.";

/// How a request is answered.
enum Answer {
    /// A whole response, after which the connection is closed.
    Full(Vec<u8>),
    /// The response comes from running git, which must not stall a tokio worker.
    Git(GitJob),
    /// A stream of status events for the device holding `cookie`.
    Events { cookie: String, gates: Gates },
}

/// An allowed request that runs git.
enum GitJob {
    Diff(PaneId),
    Close(PaneId),
}

impl GitJob {
    /// Blocks until git is done.
    fn run(self, engine: &Engine) -> Vec<u8> {
        match self {
            GitJob::Diff(pane) => diff_json(engine, pane),
            GitJob::Close(pane) => close_pane(engine, pane),
        }
    }
}

/// The answer to the request starting with `head`. Everything but the page
/// itself and a notification's button needs a paired device's cookie.
#[allow(clippy::too_many_arguments)]
fn answer(
    engine: &Engine,
    head: &[u8],
    body: &[u8],
    devices: &Mutex<Devices>,
    actions: &Mutex<Actions>,
    status: &watch::Sender<WebStatus>,
    port: u16,
    gates: Gates,
    quick: &[String],
    now_ms: u64,
) -> Answer {
    let req = match parse_head(head, port) {
        Ok(req) => req,
        Err(reject) => return Answer::Full(refusal(reject.code())),
    };
    match &req.route {
        Route::Act(token) => {
            return Answer::Full(act(engine, actions, &req, token, gates.reply, now_ms));
        }
        Route::Page => {
            let page = response(200, "text/html; charset=utf-8", "", PAGE.as_bytes());
            return Answer::Full(page);
        }
        Route::Pair => return Answer::Full(pair(devices, status, &req, port, now_ms)),
        _ => {}
    }
    let paired = req
        .cookie
        .as_deref()
        .and_then(|cookie| lock(devices).check(cookie, now_ms));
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
            let body = status_json(engine, allowed.reply, allowed.spawn, quick, now_ms).to_string();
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
fn act(
    engine: &Engine,
    actions: &Mutex<Actions>,
    req: &Req,
    token: &str,
    reply_on: bool,
    now_ms: u64,
) -> Vec<u8> {
    if !reply_on {
        return refusal(404);
    }
    if !req.reply_header {
        return refusal(403);
    }
    // Unlocked again before the engine is asked anything.
    let taken = lock(actions).take(token, now_ms);
    match taken {
        Some((pane, since, act)) => outcome(perform(engine, pane, since, &act)),
        None => refusal(403),
    }
}

/// Trades a pairing code for a cookie, or says to scan again.
fn pair(
    devices: &Mutex<Devices>,
    status: &watch::Sender<WebStatus>,
    req: &Req,
    port: u16,
    now_ms: u64,
) -> Vec<u8> {
    let not_paired = || response(403, "text/html; charset=utf-8", "", NOT_PAIRED.as_bytes());
    let Some(code) = req.code.as_deref() else {
        return not_paired();
    };
    let mut devices = lock(devices);
    match devices.redeem(code, &req.user_agent, now_ms) {
        Ok(Some(token)) => {
            let listed = devices.listed();
            status.send_modify(|status| {
                status.pair = None;
                status.devices = listed;
            });
            let cookie = format!(
                "Location: /\r\nSet-Cookie: octo_{port}={token}; Path=/; HttpOnly; \
                 SameSite=Strict; Max-Age=2592000\r\n"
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

/// A response that carries only its status code.
fn refusal(code: u16) -> Vec<u8> {
    response(code, "text/plain", "", b"")
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use octo_core::EngineConfig;
    use octo_protocol::HookEvent;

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
        parse_head(format!("{line}\r\nHost: x\r\n\r\n").as_bytes(), 7878)
    }

    #[test]
    fn parses_the_three_routes() {
        let page = req("GET /?t=abc HTTP/1.1").unwrap();
        assert_eq!(page.route, Route::Page);
        assert_eq!(page.code, None);
        let status = req("GET /api/status?x=1 HTTP/1.0").unwrap();
        assert_eq!(status.route, Route::Status);
        let tail = req("GET /api/panes/7/tail HTTP/1.1").unwrap();
        assert_eq!(tail.route, Route::Tail(PaneId(7)));
        assert_eq!(tail.cookie, None);
        let diff = req("GET /api/panes/3/diff HTTP/1.1").unwrap();
        assert_eq!(diff.route, Route::Diff(PaneId(3)));
    }

    #[test]
    fn parses_the_events_route() {
        let events = req("GET /api/events HTTP/1.1").unwrap();
        assert_eq!(events.route, Route::Events);
        let post = req("POST /api/events HTTP/1.1");
        assert_eq!(post, Err(Reject::Method));
    }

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
    fn parses_pair_cookie_and_user_agent() {
        let pair = req("GET /pair?x=1&c=abc HTTP/1.1").unwrap();
        assert_eq!(pair.route, Route::Pair);
        assert_eq!(pair.code.as_deref(), Some("abc"));
        assert_eq!(req("GET /pair HTTP/1.1").unwrap().code, None);

        let with = |headers: &str, port| {
            let head = format!("GET /api/status HTTP/1.1\r\n{headers}\r\n");
            parse_head(head.as_bytes(), port).unwrap()
        };
        let got = with(
            "Cookie: a=1; octo_7878=tok; octo_9=other\r\nUser-Agent: Foo/1\r\n",
            7878,
        );
        assert_eq!(got.cookie.as_deref(), Some("tok"));
        assert_eq!(got.user_agent, "Foo/1");
        // Another session's cookie, or a longer name, is not ours.
        assert_eq!(with("cookie: octo_9=other\r\n", 7878).cookie, None);
        assert_eq!(with("Cookie: octo_78789=x\r\n", 7878).cookie, None);
        assert_eq!(
            with("cookie: octo_9=other\r\n", 9).cookie.as_deref(),
            Some("other")
        );
        let long = format!("User-Agent: {}\r\n", "x".repeat(500));
        assert_eq!(with(&long, 1).user_agent.len(), 200);
        assert_eq!(with("", 1).user_agent, "");
    }

    #[test]
    fn parses_the_reply_request() {
        let post = |headers: &str| {
            let head = format!("POST /api/panes/7/reply HTTP/1.1\r\n{headers}\r\n");
            parse_head(head.as_bytes(), 7878)
        };
        let full = post("Content-Length: 12\r\nX-Octo-Reply: 1\r\n").unwrap();
        assert_eq!(full.route, Route::Reply(PaneId(7)));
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
    fn parses_the_close_request() {
        let post = |headers: &str| {
            let head = format!("POST /api/panes/7/close HTTP/1.1\r\n{headers}\r\n");
            parse_head(head.as_bytes(), 7878)
        };
        let full = post("Content-Length: 2\r\nX-Octo-Reply: 1\r\n").unwrap();
        assert_eq!(full.route, Route::Close(PaneId(7)));
        assert_eq!((full.body_len, full.reply_header), (2, true));

        assert_eq!(post(""), Err(Reject::BadRequest));
        assert_eq!(post("Content-Length: 4097\r\n"), Err(Reject::BadRequest));
        let get = req("GET /api/panes/7/close HTTP/1.1");
        assert_eq!(get, Err(Reject::Method));
    }

    #[test]
    fn parses_the_spawn_request() {
        let post = |headers: &str| {
            let head = format!("POST /api/spawn HTTP/1.1\r\n{headers}\r\n");
            parse_head(head.as_bytes(), 7878)
        };
        let full = post("Content-Length: 12\r\nX-Octo-Reply: 1\r\n").unwrap();
        assert_eq!(full.route, Route::Spawn);
        assert_eq!((full.body_len, full.reply_header), (12, true));
        assert_eq!(post("Content-Length: 4096\r\n").unwrap().body_len, MAX_BODY);

        assert_eq!(post(""), Err(Reject::BadRequest));
        assert_eq!(post("Content-Length: 4097\r\n"), Err(Reject::BadRequest));
        assert_eq!(post("Content-Length: x\r\n"), Err(Reject::BadRequest));
        let get = req("GET /api/spawn HTTP/1.1");
        assert_eq!(get, Err(Reject::Method));
    }

    #[test]
    fn refuses_what_it_does_not_serve() {
        assert_eq!(req("POST /?t=abc HTTP/1.1"), Err(Reject::Method));
        assert_eq!(req("GET /nope HTTP/1.1"), Err(Reject::NotFound));
        assert_eq!(req("GET /api/panes/x/tail HTTP/1.1"), Err(Reject::NotFound));
        assert_eq!(req("GET / SPDY/3"), Err(Reject::BadRequest));
        assert_eq!(req("GET /"), Err(Reject::BadRequest));
        assert_eq!(parse_head(b"GET / HTTP/1.1", 1), Err(Reject::BadRequest));
        assert_eq!(parse_head(b"\xff\xfe\n", 1), Err(Reject::BadRequest));
    }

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

    /// Asks `address` for the event stream as the device holding `token`.
    async fn open_events(address: &str, token: &str) -> TcpStream {
        let port = address.rsplit(':').next().unwrap();
        let request = format!("GET /api/events HTTP/1.1\r\nCookie: octo_{port}={token}\r\n\r\n");
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        stream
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

    const READ_ONLY: Gates = Gates {
        reply: false,
        spawn: Err(SpawnOff::Config),
    };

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

    /// A device store and status, and a way to ask `answer` things.
    struct Rig {
        _dir: tempfile::TempDir,
        engine: Engine,
        devices: Mutex<Devices>,
        actions: Mutex<Actions>,
        status: watch::Sender<WebStatus>,
    }

    impl Rig {
        fn new() -> Rig {
            let dir = tempfile::tempdir().unwrap();
            let devices = Devices::load(&dir.path().join("web-devices"), now_ms()).unwrap();
            Rig {
                _dir: dir,
                engine: Engine::new(EngineConfig::default()),
                devices: Mutex::new(devices),
                actions: Mutex::default(),
                status: watch::channel(WebStatus::default()).0,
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
            let answered = answer(
                &self.engine,
                head.as_bytes(),
                body,
                &self.devices,
                &self.actions,
                &self.status,
                7878,
                gates,
                &[],
                now_ms(),
            );
            let out = match answered {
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
            let answered = answer(
                &rig.engine,
                head.as_bytes(),
                b"",
                &rig.devices,
                &rig.actions,
                &rig.status,
                7878,
                Gates {
                    reply: on,
                    spawn: Err(SpawnOff::Config),
                },
                &[],
                now_ms(),
            );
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
        rig.engine = Engine::new(EngineConfig {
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

    #[test]
    fn parses_the_act_request() {
        let parse = |head: &str| parse_head(head.as_bytes(), 7878);
        let bare = parse("POST /api/act/abc HTTP/1.1\r\nX-Octo-Reply: 1\r\n\r\n").unwrap();
        assert_eq!(bare.route, Route::Act("abc".to_owned()));
        assert_eq!((bare.body_len, bare.reply_header), (0, true));
        let zero = parse("POST /api/act/abc HTTP/1.1\r\nContent-Length: 0\r\n\r\n").unwrap();
        assert_eq!(zero.body_len, 0);
        for length in ["2", "x"] {
            let head = format!("POST /api/act/abc HTTP/1.1\r\nContent-Length: {length}\r\n\r\n");
            assert_eq!(parse(&head), Err(Reject::BadRequest));
        }
        let get = parse("GET /api/act/abc HTTP/1.1\r\n\r\n");
        assert_eq!(get, Err(Reject::Method));
        for path in ["/api/act/", "/api/act/a/b"] {
            let head = format!("POST {path} HTTP/1.1\r\n\r\n");
            assert_eq!(parse(&head), Err(Reject::NotFound));
        }
        // The reply route still has to announce its body.
        let reply = parse("POST /api/panes/1/reply HTTP/1.1\r\n\r\n");
        assert_eq!(reply, Err(Reject::BadRequest));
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

    #[tokio::test]
    async fn stream_sends_a_snapshot_then_changes() {
        let rig = Rig::new();
        let token = rig.pair(false);
        let (server, mut phone) = tokio::io::duplex(64 * 1024);
        let streaming = stream_events(server, &rig.engine, &rig.devices, &token, READ_ONLY, &[]);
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
        let streaming = stream_events(server, &rig.engine, &rig.devices, &token, READ_ONLY, &[]);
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
        let streaming = stream_events(server, &rig.engine, &rig.devices, &token, READ_ONLY, &[]);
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

    #[test]
    fn page_sends_no_token() {
        assert!(!PAGE.contains("?t="), "the page still builds a token query");
        assert!(!PAGE.contains("token"), "the page still mentions a token");
        assert!(PAGE.contains("isn't paired"));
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

    #[test]
    fn page_listens_for_events() {
        assert!(PAGE.contains(r#"EventSource("/api/events")"#));
        assert!(PAGE.contains(r#""/api/status""#));
    }

    #[test]
    fn page_opens_the_linked_pane() {
        assert!(PAGE.contains(r"/^#pane=(\d+)$/.exec(location.hash)"));
        assert!(PAGE.contains("openLinked();"));
        assert!(PAGE.contains(r##"history.pushState(state, "", "#pane=" + row.id)"##));
        assert!(PAGE.contains(r#"key: "stop""#));
    }

    #[test]
    fn page_deletes_an_agent() {
        assert!(PAGE.contains(r#""/api/panes/" + id + "/close""#));
        assert!(PAGE.contains("Delete agent? Tap again"));
        assert!(PAGE.contains("sheet.showModal()"));
        assert!(PAGE.contains("toast("));
    }

    #[test]
    fn page_closes_the_view_on_back() {
        assert!(PAGE.contains(r#"addEventListener("popstate", closeView)"#));
        assert!(PAGE.contains(r#"event.key === "Escape") closeView();"#));
    }

    #[test]
    fn page_tracks_the_visual_viewport() {
        assert!(PAGE.contains(r#"visualViewport.addEventListener("resize", fitView)"#));
        assert!(PAGE.contains("var(--vh, 100dvh)"));
        assert!(PAGE.contains("new output"));
    }

    #[test]
    fn page_grows_the_reply_box() {
        assert!(PAGE.contains("growInput(row)"));
        assert!(PAGE.contains(r#"aria-label", "Send""#));
    }

    #[test]
    fn page_sends_quick_replies() {
        assert!(PAGE.contains("status.quick_replies"));
        assert!(PAGE.contains("post(id, row, { text })"));
    }

    #[test]
    fn page_shows_the_context_gauge() {
        assert!(PAGE.contains("pane.context"));
        assert!(PAGE.contains(r#""/compact""#));
        assert!(PAGE.contains("Compact?"));
    }

    #[test]
    fn page_shows_a_menu_whatever_the_state() {
        // The server decides which states may have one; the second question of
        // a prompt comes up while the pane is idle.
        assert!(PAGE.contains("row.menu = pane.menu;"));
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
}
