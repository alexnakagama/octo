# Tasks: Live updates for the phone view (SSE)
Status: not started

- [ ] 1. Add the `/api/events` route and the `Answer` split
  - edit: `crates/octo-server/src/web.rs` | read: `web.rs:477-486` (Route), `:522-600` (parse_head), `:855-905` (answer)
  - contract: `Route::Events` for `GET /api/events` (POST → 405); `enum Answer { Full(Vec<u8>), Events { cookie: String, reply: bool } }`;
    `answer(..) -> Answer` returns `Events` only for a paired device (403 otherwise, as today); `reply = reply_on && device_reply`
  - update `Rig::get` (`web.rs:1415-1433`) to unwrap `Full`; add `parses_the_events_route`, `events_need_a_paired_device`
  - done: `cargo test -p octo-server web::`

- [ ] 2. Stream writer: head, framing, change detection (pure parts)
  - edit: `crates/octo-server/src/web.rs` | read: `web.rs:825-852` (response), `:628-644` (status_json)
  - contract: `fn events_head() -> Vec<u8>` — 200, `Content-Type: text/event-stream`, `Cache-Control: no-store`,
    `X-Accel-Buffering: no`, `Connection: keep-alive`, same security headers as `response`, no Content-Length, then `retry: 3000\n\n`;
    `fn event_frame(json: &str) -> Vec<u8>` — `data: <json>\n\n` (json is single-line; assert no `\n`);
    constants `EVENT_DEBOUNCE = 250ms`, `EVENT_REFRESH = 5s`, `EVENT_PING = 15s`, `MAX_STREAMS = 4`
  - done: `cargo test -p octo-server web::tests::event_frame`

- [ ] 3. `async fn stream_events(stream, engine, devices, cookie, reply) -> io::Result<()>` (after: 2)
  - edit: `crates/octo-server/src/web.rs` | read: `crates/octo-server/src/push.rs:138-180` (subscribe/Lagged pattern), `web/devices.rs:175-190` (check)
  - contract: subscribe before the first snapshot; loop `select!` on event (→ sleep `EVENT_DEBOUNCE`, drain), refresh tick, ping tick;
    before each write `lock(devices).check(&cookie, now_ms())` — `None` ends the stream; send only if body ≠ last sent;
    `Lagged` → rebuild, `Closed` → `Ok(())`; any write error ends it
  - done: `cargo test -p octo-server web::tests::stream`

- [ ] 4. Wire streaming into `serve`/`accept` (after: 1, 3)
  - edit: `crates/octo-server/src/web.rs` | read: `web.rs:329-397` (accept, serve)
  - contract: `TIMEOUT` covers only read + answer; on `Answer::Events` drop the 16-connection permit, `try_acquire_owned` a
    `streams: Arc<Semaphore>` (MAX_STREAMS) → none left = `refusal(503)` (add 503 to `response`'s reasons); otherwise write
    `events_head` and run `stream_events` without timeout
  - tests (real TCP, model on `serves_until_turned_off` `web.rs:1254-1277`): `events_stream_a_snapshot_then_changes`
    (pair, read first `data:`, spawn/rename a pane, read a second), `events_end_when_device_revoked`,
    `events_end_when_turned_off`, `fifth_stream_gets_503`
  - done: `cargo test -p octo-server web::tests::events`

--- session cut: server -> page ---

- [ ] 5. Page: EventSource with polling fallback
  - edit: `crates/octo-server/src/web/index.html` | read: `index.html:158-181` (timer, get), `:504-578` (render, poll, visibilitychange)
  - contract: `startLive()` opens `new EventSource("/api/events")`; `onmessage` → `JSON.parse` → same path as a poll success
    (`render`, `openLinked`, clear unpaired banner) and resets an error count; `onerror`: if `readyState === 2` or 3 errors in a row
    without a message → close it, `poll()`; while live, no poll timer runs. Hidden → close the source and the timer; visible → `startLive()`.
  - tests: extend page string tests next to `page_opens_the_linked_pane` (`web.rs:1666`): `page_listens_for_events`
    (contains `EventSource("/api/events")` and still `/api/status`); `page_never_parses_text_as_markup` still passes
  - done: `cargo test -p octo-server web::tests::page`

- [ ] 6. Full verify and a manual check (after: 5)
  - run: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
  - manual: `cargo run -p octo -- --session sse` with `[web] enabled = true`; `curl -N -b 'octo_<port>=<token>' http://127.0.0.1:<port>/api/events`
    shows a snapshot, then a new `data:` when an agent changes state; then on the phone over Tailscale. Stop with `octo --session sse kill-server`.
  - done: all green; record what was/wasn't tried on a real phone

## Fresh session
- [ ] 7. Write `docs/decisions/0059-phone-live-updates.md` from `git diff` + `PLAN.md`; amend the status line of `0051-phone-view.md`
  (and `0056`'s "SSE is out of scope"); update the README phone section (no cost, streams cap)
  - done: records shipped behavior, limits (4 streams, 5 s refresh), deviations from `PLAN.md`
