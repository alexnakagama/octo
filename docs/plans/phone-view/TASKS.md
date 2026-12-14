# Tasks: phone view
Status: not started

- [ ] 1. Add the protocol types, token path and version bump
  - edit: `crates/octo-protocol/src/messages.rs`, `lib.rs`, `paths.rs` | read: `messages.rs:472-520`, `messages.rs:588-670`, `paths.rs:36-60`, `lib.rs:17`
  - contract: `ClientMsg::SetWeb { enabled: bool }`; `ServerMsg::Web(WebStatus)`; `pub struct WebStatus { pub enabled: bool, pub url: Option<String>, pub error: Option<String> }` (Serialize/Deserialize/Clone/PartialEq/Eq/Debug); `pub fn web_token_path(session: &str) -> PathBuf`; `PROTOCOL_VERSION = 21`
  - done: `cargo test -p octo-protocol`

- [ ] 2. Write the pure HTTP and JSON layer
  - edit: `crates/octo-server/src/web.rs` (new), `crates/octo-server/src/lib.rs` (`mod web;`) | read: `crates/octo-core/src/engine.rs:191-210,334-360`, `crates/octo-protocol/src/messages.rs:49-110,265-310,351-392`
  - contract: `fn parse_head(head: &[u8]) -> Result<Req, Reject>` where `Req { route: Route, token: Option<String> }` and `Route::{Page, Status, Tail(PaneId)}`. `Reject` maps to 400/404/405. It accepts only `GET` and ignores headers after the request line. `fn token_ok(given: &str, want: &str) -> bool` compares in constant time. `fn status_json(engine: &Engine, now_ms: u64) -> serde_json::Value` outputs `{workspaces:[{id,name}], panes:[{id,name,workspace,profile,state,since_s,activity,todos:{done,total,current},branch,pr}]}`. `fn tail_text(engine: &Engine, pane: PaneId, lines: usize) -> Option<String>` takes the last N lines of `capture(pane,false)`. `fn response(code: u16, ctype: &str, body: &[u8]) -> Vec<u8>` sets `Cache-Control: no-store` and `Connection: close`.
  - done: `cargo test -p octo-server --lib web`

- [ ] 3. Write the mobile page
  - edit: `crates/octo-server/src/web/index.html` (new), `web.rs` (`const PAGE: &str = include_str!(...)`)
  - contract: one self-contained file with no external assets and a dark theme close to the `octo` theme. It reads `t` from `location.search` and polls `/api/status?t=` every 2s, pausing on `visibilitychange`. Agents are listed grouped by workspace. Each row has a state dot and label (waiting at the top and highlighted), elapsed time, the activity line and a todo bar. Tapping a row toggles a `<pre>` with `/api/panes/<id>/tail`. If the fetch fails, it shows an "offline" banner. All dynamic text goes in with `textContent`.
  - done: `cargo test -p octo-server --lib web` (add a test that the page is served and contains no `innerHTML`)

- [ ] 4. Add the listener, lifecycle and token
  - edit: `crates/octo-server/src/web.rs`, `crates/octo-server/src/lib.rs` | read: `lib.rs:42-58`, `lib.rs:120-160`, `lib.rs:223-258`, `lib.rs:429-438`
  - contract: `pub struct WebConfig { pub enabled: bool, pub bind: IpAddr, pub port: u16, pub token_path: PathBuf }` is added to `ServerConfig` as `web: Option<WebConfig>`. `struct WebControl` owns an optional `JoinHandle` and a `watch::Sender<WebStatus>`. `async fn set(&mut self, on: bool)` binds or aborts the listener. A bind error sets `WebStatus.error` and never panics. `fn load_or_create_token(path) -> io::Result<String>` writes the file with mode 0600. `fn lan_ip() -> Option<IpAddr>` uses UDP connect. Each connection has an 8 KiB head limit, a 5s timeout and a `Semaphore(16)`. Port 0 is allowed and the URL reports the actual port.
  - done: `cargo test -p octo-server --lib web`

- [ ] 5. Handle `SetWeb` and push status to clients; add integration tests (after: 4)
  - edit: `crates/octo-server/src/connection.rs`, `lib.rs`, `crates/octo-server/tests/attach.rs` | read: `connection.rs:19-40`, `connection.rs:131-200`, `connection.rs:340-420`, `tests/attach.rs:18-80`, `tests/attach.rs:1090-1110`
  - contract: `SetWeb` goes to `WebControl` through an `mpsc` channel owned by `run()` and is answered with `ServerMsg::Web(status)`. `Attached` gains a `watch::Receiver<WebStatus>` and sends `ServerMsg::Web` on connect and on change (like `send_update`, connection.rs:~413). Tests on port 0: no token → 403; correct token → 200 JSON listing the spawned pane; tail returns its output; POST → 405; `SetWeb{enabled:false}` → the connection is refused.
  - done: `cargo test -p octo-server --test attach web`

--- session cut: server -> config ---

- [ ] 6. Add the `[web]` config section and wire it into the server
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs` | read: `config.rs:14-80`, `config.rs:199-260`, `config.rs:304-320`, `main.rs:490-535`
  - contract: `[web] enabled = false, port = 7878, bind = "0.0.0.0"`. A bad `bind` IP is a config error. The `ServerConfig.web` mapping always passes `Some(WebConfig{ token_path: paths::web_token_path(session), .. })` so the palette can turn the page on later.
  - done: `cargo test -p octo config`

--- session cut: config -> tui ---

- [ ] 7. Track the status and add the "Phone view" command
  - edit: `crates/octo-tui/src/app.rs`, `commands.rs` | read: `commands.rs:1-60,270-300`, `app.rs:1290-1300`, `app.rs:3400-3412`
  - contract: `App.web: Option<WebStatus>` is set on `ServerMsg::Web`. `Command::PhoneView` gets the palette name "Phone view" and prefix key `W` (check it's free), and opens `Mode::PhoneView`. In that mode, `t` sends `SetWeb{enabled: !on}` and `Esc`/`q` closes. The help screen lists it.
  - done: `cargo test -p octo-tui phone`

- [ ] 8. Draw the overlay with a QR code and add the status-line badge
  - edit: `crates/octo-tui/Cargo.toml` (+`qrcode`, `default-features = false`), `src/phone.rs` (new), `src/view.rs`, `src/status.rs` | read: `view.rs:2033-2073` (overlay pattern), `status.rs:940-960`
  - contract: `fn qr_lines(url: &str) -> Option<Vec<String>>` renders upper-half-block characters and a quiet zone. The overlay shows the QR code, the URL, "on/off", any error and the hint `t toggle · esc close`. If the QR code doesn't fit, it shows only the URL. While serving, the status line shows a small `web` segment.
  - done: `cargo test -p octo-tui phone`

## Fresh session
- [ ] 9. Write `docs/decisions/0051-phone-view.md` from `git diff` and `PLAN.md`. Add a `[web]` example to the config docs and a mention in `docs/architecture.md`.
  - done: records shipped behaviour, the security caveats (plain HTTP, token in URL) and any deviations
- [ ] 10. Run Verify, then try it by hand: `cargo run -p octo -- --session phone`, open the palette and turn on "Phone view", scan the QR code from a phone on the same Wi-Fi, then `octo --session phone kill-server`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
