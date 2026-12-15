# Tasks: device pairing
Status: not started

- [ ] 1. Add the protocol types and bump the version
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` | read: `crates/octo-protocol/src/messages.rs:583-604`, `:690`, `crates/octo-protocol/src/lib.rs:17`
  - contract: `PROTOCOL_VERSION = 23`; `ClientMsg::{WebPair { reply: bool }, WebCancelPair, WebRevoke { id: Option<String> }}`; `WebStatus` + `pair: Option<WebPairCode>`, `devices: Vec<WebDevice>`, `reply: bool` (`url` = base URL, no token); `pub struct WebPairCode { url: String, alt_url: Option<String>, reply: bool, expires_ms: u64 }`; `pub struct WebDevice { id, name: String, created_ms, last_seen_ms: u64, reply: bool }` (same derives as `WebStatus`)
  - done: `cargo test -p octo-protocol`

- [ ] 2. Write the device store
  - edit: `crates/octo-server/src/web/devices.rs` (new), `crates/octo-server/src/web.rs` (`mod devices;`, move random bytes out of `load_or_create_token`) | read: `crates/octo-server/src/web.rs:361-389`, `:507-517`
  - contract: `fn random_hex(bytes: usize) -> io::Result<String>`; `Devices::load(path: &Path, now_ms: u64) -> io::Result<Devices>` (missing file → empty; drops devices unseen for 30 days); `new_code(&mut self, reply: bool, now_ms) -> io::Result<String>` (2 min, replaces the old code); `cancel_code(&mut self)`; `pending(&self, now_ms) -> Option<(&str, bool, u64)>`; `redeem(&mut self, code: &str, user_agent: &str, now_ms) -> io::Result<Option<String>>` (works once, constant-time, saves); `check(&mut self, token: &str, now_ms) -> Option<bool>` (Some(reply); updates last_seen, saves if more than 1 h since the last save); `revoke(&mut self, id: Option<&str>) -> io::Result<bool>`; `listed(&self) -> Vec<WebDevice>`; `fn device_name(user_agent: &str) -> String`; save = temp file + rename, mode 0600
  - done: `cargo test -p octo-server --lib web::devices` (tests: code expires, is single-use, is replaced; 30-day drop; revoke one/all; file mode 0600; names from Android Chrome, iPhone Safari, Firefox, and empty UA strings)

- [ ] 3. Point the config at the devices file
  - edit: `crates/octo-protocol/src/paths.rs`, `crates/octo/src/main.rs`, `crates/octo-server/src/web.rs` (`WebConfig`, test helpers at `:847`, `:946`) | read: `crates/octo-protocol/src/paths.rs:33-37`, `crates/octo/src/main.rs:506-515`, `crates/octo-server/src/web.rs:97-110`
  - contract: `paths::web_devices_path(session) -> PathBuf` (`<session>.web-devices`) replaces `web_token_path`; `WebConfig.token_path` → `devices_path`; also `crates/octo-server/tests/attach.rs:47`
  - done: `cargo build --all-targets`

- [ ] 4. Parse cookie, User-Agent and `/pair`
  - edit: `crates/octo-server/src/web.rs` | read: `crates/octo-server/src/web.rs:393-410` (`Route`, `Req`), `:430-492` (`parse_head`), `:614-640` (`response`), `:777-788`
  - contract: `Route::Pair`; `Req` drops `token`, gains `code: Option<String>` (`c=`), `cookie: Option<String>` (value of `octo_<port>` from `Cookie:`; `parse_head(head, port: u16)`), `user_agent: String` (at most 200 chars); `response(code, ctype, extra_headers: &str, body)`; reason for 303 = "See Other"
  - done: `cargo test -p octo-server --lib web::tests::parses`

- [ ] 5. Authenticate with devices when answering (after: 2, 4)
  - edit: `crates/octo-server/src/web.rs` | read: `crates/octo-server/src/web.rs:232-282` (`accept`, `serve`), `:519-531` (`status_json`), `:643-677` (`answer`), `:969-984`
  - contract: `answer(engine, head, body, devices: &Mutex<Devices>, status: &watch::Sender<WebStatus>, port, reply_on, now_ms)`; `/` is served to everyone; `/pair` → 303 `Location: /` + `Set-Cookie` (format in PLAN) and the status gets the device and loses the code, or 403 HTML; API without a valid cookie → 403; reply → 404 if `!reply_on`, 403 if the device is read-only; `status_json` `reply = reply_on && device.reply`
  - done: `cargo test -p octo-server --lib web::tests` (replaces `serves_the_page_only_with_the_token` with `pairs_once_then_serves_by_cookie` and `read_only_devices_cannot_reply`)

- [ ] 6. Route pairing and revocation through the daemon
  - edit: `crates/octo-server/src/web.rs` (`WebRequest`, `WebHandle`, `WebControl`), `crates/octo-server/src/lib.rs`, `crates/octo-server/src/connection.rs` | read: `crates/octo-server/src/web.rs:112-222`, `crates/octo-server/src/lib.rs:98-110`, `:178-182`, `crates/octo-server/src/connection.rs:55-68`, `:228-236`, `:394-410`
  - contract: `pub(crate) enum WebOp { Set(bool), Pair(bool), CancelPair, Revoke(Option<String>) }`; `WebRequest { op, reply }`; `WebHandle::request(&self, op) -> Option<WebStatus>` (`set` stays as a wrapper); `WebControl::new` loads `Devices` lazily at `start`; `Pair` when off → status unchanged; every status carries `devices` and `pair` (`url` from the code + base URL); the three new messages are handled where `SetWeb` is, and are refused off-connection with `OFF_CONNECTION`
  - done: `cargo test -p octo-server --lib`

- [ ] 7. Make the page work with the cookie
  - edit: `crates/octo-server/src/web/index.html`, `crates/octo-server/src/web.rs` (test only) | read: `crates/octo-server/src/web/index.html:125-160`, `:234-260`
  - contract: drop `token` and every `?t=`; a 403 from `/api/status` stops polling and shows the banner "This phone isn't paired. In octo, open Phone view (prefix W) and scan the code."
  - done: `cargo test -p octo-server --lib web::tests::page_` (new `page_sends_no_token` checks that `PAGE` has no `?t=`; `page_never_parses_text_as_markup` still passes)

- [ ] 8. Update the integration test
  - edit: `crates/octo-server/tests/attach.rs` | read: `crates/octo-server/tests/attach.rs:30-47`, `:1147-1203`
  - contract: turn the page on → `WebPair { reply: false }` → `GET /pair?c=` gives 303 + cookie → `/api/status` with the cookie gives 200 and lists the pane → `WebRevoke { id: None }` → 403
  - done: `cargo test -p octo-server --test attach web_view`

--- session cut: server -> tui ---

- [ ] 9. Add the TUI keys and state
  - edit: `crates/octo-tui/src/app.rs` | read: `crates/octo-tui/src/app.rs:136-180` (`Mode`), `:1432-1441`, `:1921-1960` (theme picker pattern), `:3450-3460`, `:4396-4420`
  - contract: `App.pair_reply: bool`; `Mode::PhoneDevices { selected: usize }`; opening Phone view sends `WebPair { reply: pair_reply }` when on; `t` on → `[SetWeb{true}, WebPair{..}]`; `n` new code; `r` switches `pair_reply` and sends a new code (ignored when `!web.reply`); `d` → `PhoneDevices`; Esc/q close and send `WebCancelPair`; in `PhoneDevices`, ↑/↓/j/k move, `x` → `WebRevoke{Some(id)}`, `X` → `WebRevoke{None}`, Esc goes back
  - done: `cargo test -p octo-tui phone_`

- [ ] 10. Draw the code, its deadline and the device list
  - edit: `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/status.rs` | read: `crates/octo-tui/src/view.rs:555-556`, `:2064-2155` (`draw_phone_view`), `:2326-2380` (`draw_theme_menu`), `:3321-3379`, `crates/octo-tui/src/status.rs:97`, `:401`
  - contract: QR from `pair.url`; a line `single use · expires HH:MM:SS · read-only|can reply`; `code expired, press n` once past `expires_ms`; `replies are off in config` when `!reply`; `draw_phone_devices` rows: name, id, `reply`/`read`, last seen; status hints updated for both modes
  - done: `cargo test -p octo-tui phone_` (TestBackend: code line, expired line, device list, empty list)

- [ ] 11. Try it by hand
  - contract: `cargo run -p octo -- --session pair` with `[web] enabled = true`; scan the code on a phone; check that the URL bar shows no secret, that rescanning the same QR fails, that revoking works and reloading shows "not paired", and that a read-only device has no reply box; `octo --session pair kill-server`
  - done: results noted under this task, including anything not tried

## Fresh session
- [ ] 12. Document it
  - edit: `README.md:255-318`, `docs/decisions/0051-phone-view.md` (routes, token, revoking; "Amended by"), `docs/decisions/0052-phone-reply.md` ("Amended by"), `docs/decisions/0055-device-pairing.md` (new)
  - contract: README explains pairing, read/reply, revoking, 30-day expiry, that the old `.web-token` can be deleted, and that this is still plain HTTP; ADR from `git diff` + `PLAN.md`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
