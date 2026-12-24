use super::*;
use crate::web::request::{MAX_BODY, Reject, Req, Route, parse_head};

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
fn token_must_match_exactly() {
    assert!(token_ok("abc", "abc"));
    assert!(!token_ok("abd", "abc"));
    assert!(!token_ok("ab", "abc"));
    assert!(!token_ok("abcd", "abc"));
    assert!(!token_ok("", ""));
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
