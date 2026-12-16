Status: done 2026-12-16
# Live updates for the phone view (SSE)
**Goal:** The phone page gets `/api/status` pushed over a long-lived `GET /api/events`
(Server-Sent Events) instead of polling every 2 s; polling stays as the fallback.
**ADR:** extends `docs/decisions/0051-phone-view.md`, `0056`, `0057`; new ADR 0059 at the end.

## Decisions
- Payload = the exact `status_json` body as one `data:` line per event — the page reuses `render`.
- Per-stream task: subscribe to `Engine::subscribe()` first, send a snapshot, then on any event
  wait 250 ms (debounce), rebuild `status_json`, send only if the string differs from the last sent.
- Also rebuild every 5 s even without events: `changes`, `pr` and `menu` aren't all evented
  (menu comes from screen `Output`, which is evented, but diff stats/PR may not be).
- `RecvError::Lagged` → just rebuild (state is re-read anyway); `Closed` → end the stream.
- Keep-alive `: ping\n\n` every 15 s; `retry: 3000` sent once at the start.
- Auth re-checked with `Devices::check` before every write: a revoked device's stream ends.
- Streams leave the 16-connection semaphore and the 5 s `TIMEOUT` once the head is answered;
  their own cap `MAX_STREAMS = 4` (5th gets 503).
- `answer` stays sync: it returns `Answer::Full(Vec<u8>)` or `Answer::Events { cookie, reply }`;
  `serve` does the async streaming. No new crate (tokio `broadcast`, `time` already there).
- Turning the page off aborts `accept`, whose `JoinSet` drop aborts the streams — no extra wiring.
- Page: `EventSource("/api/events")` while visible; closed on `visibilitychange` hidden.
  On error with `readyState === CLOSED` (403 or other non-200) or 3 errors without a message →
  fall back to the existing `poll()` loop, which already shows "not paired" on 403.
  A later visible transition retries SSE.
- No postcard change → `PROTOCOL_VERSION` unchanged.

## Assumptions
- `PaneUpdated` covers state/activity/todos changes ⚠ (todos/PR not verified as evented; the 5 s rebuild covers it).
- Mobile Safari/Chrome send the `SameSite=Strict` cookie on same-origin `EventSource` (they should).
- Rebuilding `status_json` ≤4×/s per stream is cheap enough (it locks waiting panes for `menu`).

## Touches
- `crates/octo-server/src/web.rs` (modify), `crates/octo-server/src/web/index.html` (modify),
  `docs/decisions/0059-phone-live-updates.md` (new), `docs/decisions/0051-phone-view.md` (status line), README phone section.

## Risks
- Busy agents emit `Output` constantly → rebuild every 250 ms per stream while anything works; dedupe keeps traffic low, CPU is the cost.
- Proxies (`tailscale serve`) may buffer: send `X-Accel-Buffering: no` and flush after each write.
- A half-open TCP connection (phone lost signal) is only noticed when a write fails — the 15 s ping bounds it.
