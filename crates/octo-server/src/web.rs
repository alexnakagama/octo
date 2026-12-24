//! The phone view: a status page served over HTTP to the devices paired with
//! the session. It only reads, apart from the reply and spawn routes. Every
//! connection closes after one response, except an event stream.

pub(crate) mod actions;
mod address;
mod devices;
mod request;
mod response;
mod routes;
mod serve;
mod status;
#[cfg(test)]
mod tests;

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use octo_core::Engine;
use octo_protocol::{ClientMsg, WebPairCode, WebStatus, now_ms};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use actions::Actions;
use address::{addresses, lan_ip, reply_bind, tailscale_ip};
use devices::Devices;
use serve::accept;

/// Which address the phone view listens on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebBind {
    /// A given address; the unspecified one listens everywhere.
    Ip(IpAddr),
    /// This computer's Tailscale address only.
    Tailscale,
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

/// What answering a request takes, whichever phone it comes from.
#[derive(Clone)]
struct Context {
    engine: Engine,
    devices: Arc<Mutex<Devices>>,
    actions: Arc<Mutex<Actions>>,
    status: Arc<watch::Sender<WebStatus>>,
    /// The port the page is served on, which names its cookie.
    port: u16,
    /// What the config allows; a device may be allowed less.
    gates: Gates,
    /// The config's quick replies.
    quick: Arc<[String]>,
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
        let context = Context {
            engine: self.engine.clone(),
            devices,
            actions: Arc::clone(&self.actions),
            status: Arc::clone(&self.status),
            port,
            gates: Gates {
                reply: config.reply,
                spawn: if config.reply && config.spawn {
                    Ok(())
                } else {
                    Err(SpawnOff::Config)
                },
            },
            quick: config.quick_replies.as_slice().into(),
        };
        self.listener = Some(tokio::spawn(accept(listener, context)));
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
