# Tasks: reply from the phone view
Status: not started

- [ ] 1. Add `Engine::answer_prompt` to octo-core
  - edit: `crates/octo-core/src/engine.rs` | read: `crates/octo-core/src/engine.rs:103-130`, `:720-745`, `:1191-1211`
  - contract: `pub fn answer_prompt(&self, pane: PaneId, since: u64, key: u8) -> Result<(), CoreError>`. Under the pane lock: refuse unless state is `Waiting`, activity kind is `Permission` and `info.state_since == since`. Key must be `b'1'|b'2'|b'3'|0x1b`. Then do the same as `write` (sets `awaiting_turn`). New variant `CoreError::Stale` ("has moved on") for the since mismatch; other refusals reuse `CoreError::Queue(&'static str)`.
  - done: `cargo test -p octo-core answer_prompt`

- [ ] 2. Add `reply` to the `[web]` config and `WebConfig`
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `crates/octo-server/src/web.rs` (struct only), `crates/octo-server/tests/attach.rs` (struct literal at :40-45; mechanical) | read: `crates/octo/src/config.rs:42-48,108-112,299-312`, `crates/octo/src/main.rs:505-515`
  - contract: `Web { reply: bool }` (default false), `RawWeb.reply: Option<bool>`, `WebConfig { reply: bool }` passed through in main.rs. Extend `the_web_section_is_read`.
  - done: `cargo test -p octo config && cargo build`

--- session cut: core/config -> web server ---

- [ ] 3. Parse the reply request in web.rs
  - edit: `crates/octo-server/src/web.rs` | read: `crates/octo-server/src/web.rs:201-226,271-334`
  - contract: `Route::Reply(PaneId)` for `POST /api/panes/<id>/reply`. `parse_head` now also reads headers: `Content-Length` (required for POST, ≤ `MAX_BODY = 4096`) and `X-Octo-Reply`. `Req` gains `body_len: usize, reply_header: bool`. POST on any other route → 405, GET on reply → 405. `serve` keeps reading after `\r\n\r\n` until `body_len` bytes (still inside TIMEOUT) and passes `body: &[u8]` to `answer`.
  - done: `cargo test -p octo-server web::tests::parses`

- [ ] 4. Answer the reply route and expose what the page needs
  - edit: `crates/octo-server/src/web.rs` | read: `crates/octo-server/src/web.rs:350-445`
  - contract: `answer(engine, head, body, token, reply_on, now_ms)`. Order: token → 403, reply off → 404, missing header → 403, bad JSON or both/neither of text/key → 400. Text checks `since` against `engine.panes()`, then `engine.queue`. Key calls `answer_prompt`. Maps: Ok → 204, `Stale`/since mismatch → 409, other `CoreError` → 422 with `text/plain` reason, unknown pane → 404. `pane_json` adds `state_since` (ms) and `activity_kind` ("tool"|"permission"|"turn_done"|null). `status_json` adds `"reply": reply_on`.
  - done: `cargo test -p octo-server web::tests`

- [ ] 5. Reply box on the page
  - edit: `crates/octo-server/src/web/index.html` | read: `crates/octo-server/src/web/index.html:90-140,166-217`
  - contract: only when `status.reply`. On an open tail of a non-shell, non-exited pane, show a textarea + Send. When `activity_kind == "permission"` and state is waiting, show buttons 1 / 2 / 3 / Deny instead. `fetch` POST with `X-Octo-Reply: 1`, JSON body with the row's last `state_since`. 409 → "moved on, check again" (keep the text). 422 → show the reason via `textContent`. Disable while sending; clear the text on 204; refresh status right away.
  - done: `cargo test -p octo-server page_never_parses_text_as_markup` (still passes) + by hand: `cargo run -p octo -- --session phone-test`, phone on the same Wi-Fi

- [ ] 6. End-to-end test over the socket
  - edit: `crates/octo-server/tests/attach.rs` | read: `crates/octo-server/tests/attach.rs:28-50,1145-1190`
  - contract: new `web_reply_reaches_the_agent_only_when_enabled`: reply off → 404; on, without header → 403; stale `since` → 409, nothing sent; shell pane → 422; good text → 204 and the pasted text appears in the tail.
  - done: `cargo test -p octo-server --test attach web_reply`

## Fresh session
- [ ] 7. Write `docs/decisions/0052-phone-reply.md` from `git diff` + `PLAN.md`. Mark ADR 0051 "Amended by 0052" and update its Security section for write access. Update `README.md` (`[web]` block + warning), `docs/agents.md` (`reply` key) and `docs/architecture.md` (web routes).
  - done: records shipped behavior and deviations from PLAN.md, then Verify: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
