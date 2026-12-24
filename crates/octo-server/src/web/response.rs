//! Writing responses and event frames.

/// A whole response, after which the connection is closed. `extra_headers`
/// is zero or more complete header lines, each ending in `\r\n`.
pub(super) fn response(code: u16, ctype: &str, extra_headers: &str, body: &[u8]) -> Vec<u8> {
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
pub(super) fn events_head() -> Vec<u8> {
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
pub(super) fn event_frame(json: &str) -> Vec<u8> {
    debug_assert!(!json.contains('\n'), "an event's data must be one line");
    format!("data: {json}\n\n").into_bytes()
}

/// A response that carries only its status code.
pub(super) fn refusal(code: u16) -> Vec<u8> {
    response(code, "text/plain", "", b"")
}
