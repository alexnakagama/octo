# ADR 0059: Live updates for the phone view

Status: Accepted
Date: 2026-12-16
Amends: [ADR 0051](0051-phone-view.md) (one response per connection; polling every 2 s),
[ADR 0056](0056-phone-screen-view.md) (SSE was out of scope)
Extends: [ADR 0055](0055-device-pairing.md) (device pairing),
[ADR 0057](0057-phone-menu-choice.md) (the menu in the status)

## Context

The phone page polled `/api/status` every 2 s: a new connection each time, whether or not
anything had changed, and up to 2 s before a waiting agent showed up. The engine already
broadcasts events, and the data only flows one way, so Server-Sent Events fit without a
new dependency or a WebSocket handshake.

## Decision

**Route.** `GET /api/events` answers a paired device with `text/event-stream` and keeps
the connection open; without a paired cookie it is 403. Each event is one `data:` line
holding the same JSON as `/api/status`, which stays. The stream starts with
`retry: 3000` and sends `X-Accel-Buffering: no`. There is no postcard change, so
`PROTOCOL_VERSION` is unchanged.

**When it sends.** Each stream subscribes to the engine, then sends a snapshot. After an
engine event (or a lagged receiver) it waits 250 ms, drops what piled up and rebuilds the
status. It also rebuilds every 5 s, since not everything in the status is announced. A
rebuild is sent only if it differs from the last one. A `: ping` comment goes out every
15 s.

**When it ends.** The stream ends when the phone hangs up, when a write fails or takes
longer than 5 s, when the device is no longer paired (checked on every wake-up, before
anything is written), and when the phone view is turned off.

**Limits.** At most 4 streams are open at once; another gets 503. Reading the request and
deciding the answer keep the 5 s timeout and count against the 16 connections. An open
stream has no overall timeout and gives its connection slot back.

**The page** opens an `EventSource` while it is visible and closes it when hidden. If the
source is closed by the browser (403, 503 or another non-200) or errs 3 times without a
message in between, the page falls back to polling every 2 s. The next time the page
becomes visible it tries the stream again.

**No side fetches.** While the stream is open, the page doesn't fetch `/api/status` after
an answer or a start: that response could arrive after a newer status from the stream and
put an answered question back, and the stream sends only changes, so it would stay.

## Consequences

- The status contains `since_s`, so with agents listed it differs from one second to the
  next. The "only if it differs" check mostly saves traffic with no agents; otherwise an
  idle page gets an update about every 5 s.
- While an agent is printing, each stream rebuilds the status about every 250 ms. That
  costs daemon CPU, per open page.
- The 4 streams are shared by all devices and tabs. A page past the cap works, by
  polling, and stays on polling until it is hidden and shown again.
- A revoked device's stream ends at its next wake-up, at most 5 s later.
- A phone that vanishes without closing the connection holds its slot until a write
  fails or times out.

## Deviations from the plan

- The stream also watches for the client's end of file, so hanging up frees its slot at
  once instead of at the next failed write, and each write has a 5 s timeout.
- The plan expected deduplication to keep traffic low; `since_s` limits that, as above.
- The existing reply-body struct `Answer` was renamed `ReplyBody` to free the name.
- The tests need tokio's `test-util` feature, as a dev-dependency only.

## Verification

Unit tests and tests over real TCP cover the framing, a snapshot followed by a change,
pings, revocation, turning the view off and the fifth stream's 503. The page's part is
covered only by a test that it references the route. By hand, `curl -N` against an
isolated session received a snapshot, then new events on a pane spawn and on
working → idle. **Not tried: the page's JavaScript in a browser (including the polling
fallback), a real phone, or Tailscale.**
