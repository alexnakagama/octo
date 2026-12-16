# Tasks: push notifications
Status: not started

- [ ] 1. Add `push.rs` with the config type, the message builder and the blocking sender
  - edit: `crates/octo-server/src/push.rs` (new), `crates/octo-server/src/lib.rs` (`mod push; pub use push::PushConfig;` next to lines 4-11) | read: `crates/octo-server/src/notify.rs:1-60`, `crates/octo-server/src/update.rs:55-75`
  - contract: `pub struct PushConfig { pub url: String, pub token: Option<String>, pub delay: Duration }` (Debug, Clone, PartialEq, Eq)
  - contract: `pub(crate) struct PushMsg { title: String, body: String, click: Option<String> }`; `pub(crate) fn message(info: &PaneInfo, page: Option<&str>) -> PushMsg`. The click is `format!("{page}#pane={}", info.id)` (page already ends with `/`). It must never include `info.activity`.
  - contract: `pub(crate) fn send(cfg: &PushConfig, msg: &PushMsg) -> Result<(), String>` (blocking). Headers: `Title`, `Tags: octopus`, `Click` when set, `Authorization: Bearer <token>` when set. Timeout 5 s. Non-2xx → Err.
  - done: `cargo test -p octo-server push::` (tests: message has no activity text; click only when page is Some; `send` against a `std::net::TcpListener` on 127.0.0.1 captures method, path, headers and body; 500 → Err)

- [ ] 2. Add the delayed scheduler and its event loop
  - edit: `crates/octo-server/src/push.rs` | read: `crates/octo-server/src/notify.rs:134-185`, `crates/octo-server/src/lib.rs:410-440`
  - contract: `pub(crate) struct PushWatcher` with `observe(&mut self, info: &PaneInfo, now: Instant) -> Option<u64>` (returns the `state_since` to check later, only on the change into `needs_attention()`, with a 10 s cooldown per pane), `forget(PaneId)`, `resync(&[PaneInfo])`. It ignores attachment.
  - contract: `pub(crate) fn still_waiting(panes: &[PaneInfo], id: PaneId, since: u64) -> bool`
  - contract: `pub(crate) async fn push_when_waiting(engine: Engine, cfg: PushConfig, web: watch::Receiver<WebStatus>)`. On `Some(since)`: spawn a task that does `sleep(cfg.delay)`, then `still_waiting(&engine.panes(), …)`, then `message(&info, web.borrow().url.as_deref())` and `spawn_blocking(send)`. Errors are only `warn!`. Handle Lagged the way `notify_while_detached` does.
  - done: `cargo test -p octo-server push::` (watcher: first waiting → Some, repeat → None, cooldown, resync is quiet; still_waiting false on another `state_since` or state)

- [ ] 3. Wire it into the daemon
  - edit: `crates/octo-server/src/lib.rs` (field `pub push: Option<PushConfig>` in `ServerConfig` at 44-63; spawn after `web` is built at 100-103 using `web.subscribe()`; abort alongside `notifications` at 148-154 and its shutdown), `crates/octo-server/tests/attach.rs` (`push: None` at 33, 782, 1005, 1103; plus one test with a 127.0.0.1 listener as `url` and `delay: 0` that makes a pane wait and asserts one POST arrives), `crates/octo/src/main.rs:492-510` (`push: None` for now)
  - done: `cargo test -p octo-server --test attach push`

--- session cut: octo-server -> octo binary / page ---

- [ ] 4. Parse `[push]` from the config file and pass it to the daemon
  - edit: `crates/octo/src/config.rs` (`pub push: Option<Push>` on `Config` at 17-40, default None at 81; `RawPush { url, token, delay_s }` with `deny_unknown_fields` next to `RawWeb` at 115; `fn parse_push(raw: RawPush) -> Result<Option<Push>>` next to `parse_web` at 308), `crates/octo/src/main.rs:492-510` (map to `octo_server::PushConfig`)
  - contract: no `url` → None. A `url` that doesn't start with `http://`/`https://` → Err. A `token` without a `url` → Err. `delay_s` defaults to 30.
  - done: `cargo test -p octo config` (new tests `the_push_section_is_read`, `a_bad_push_section_is_an_error`, next to `the_web_section_is_read` at 382)

- [ ] 5. Open the agent named by `#pane=<id>` on the phone page
  - edit: `crates/octo-server/src/web/index.html` (in `render`/`poll`, script at 200-566; the row toggle is the `head` click handler in `newRow`), `crates/octo-server/src/web.rs` (test near `page_never_parses_text_as_markup` at 1655 asserting the page handles `#pane=`)
  - contract: after the first successful render, if `/^#pane=(\d+)$/` matches and the row exists and is closed, open it (same path as a tap), `scrollIntoView({block: "start"})`, then `history.replaceState(null, "", location.pathname)`. An unknown id does nothing. It runs once.
  - done: `cargo test -p octo-server web::tests`

## Fresh session
- [ ] 6. Document `[push]` in `README.md` under `## Configuration` (line 230): an example ntfy config, the random-topic/self-host warning, the delay, and that it ignores attachment
  - done: `grep -n "\[push\]" README.md`
- [ ] 7. Write `docs/decisions/0058-push-notifications.md` from `git diff` + `PLAN.md`; add "Extended by 0058" to the status lines of ADR 0007 and 0051
  - done: records shipped behavior, deviations from `PLAN.md`, and whether it was tried on a real phone
