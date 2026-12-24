//! Reading requests, and what they ask for.

use std::io;

use octo_protocol::PaneId;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;

/// The longest request head that is read.
pub(super) const MAX_HEAD: usize = 8 * 1024;

/// The longest request body that is read.
pub(super) const MAX_BODY: usize = 4096;

/// The head and the body of the request, or `None` if it is cut short or too
/// long. All that was announced is read: closing with input unread would reset
/// the connection and could lose the response.
pub(super) async fn read_request(stream: &mut TcpStream) -> io::Result<Option<(Vec<u8>, Vec<u8>)>> {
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

/// What a request asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Route {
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
pub(super) struct Req {
    pub route: Route,
    /// The pairing code in `?c=`.
    pub code: Option<String>,
    /// The value of this session's `octo_<port>` cookie.
    pub cookie: Option<String>,
    /// The `User-Agent`, cut to 200 characters.
    pub user_agent: String,
    /// How many bytes follow the head; 0 unless the route takes a body.
    pub body_len: usize,
    /// Whether it carries `X-Octo-Reply: 1`, which another site's page can't
    /// send without asking first.
    pub reply_header: bool,
}

/// Why a request is not served, apart from its token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reject {
    BadRequest,
    NotFound,
    Method,
}

impl Reject {
    pub(super) fn code(self) -> u16 {
        match self {
            Reject::BadRequest => 400,
            Reject::NotFound => 404,
            Reject::Method => 405,
        }
    }
}

/// Reads the request line and the few headers that matter.
pub(super) fn parse_head(head: &[u8], port: u16) -> Result<Req, Reject> {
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
