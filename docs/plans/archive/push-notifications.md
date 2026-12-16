Status: done 2026-12-16
# Push notifications
**Goal:** When an agent starts waiting, the daemon POSTs to an ntfy topic so the phone gets a lock-screen notification; tapping it opens the phone view at that agent.   **ADR:** extends `docs/decisions/0007-daemon-notifications.md`, `0051-phone-view.md` (new ADR 0058 at the end)

## Decisions
- ntfy only (plain `POST <topic url>` with headers) — the simplest sink; a generic webhook or Web Push can come later.
- Body holds **the name and state only** (`Title: <name> is waiting`, body `waiting for you`). No activity or screen text leaves the machine.
- Only on the **change to waiting**. Exit and PR trouble don't push.
- **Ignores attachment, uses a delay instead:** fires only if the pane is still waiting with the same `state_since` after `delay_s` (default 30). A TUI often stays attached after you walk away, so ADR 0007's "only while detached" would miss most cases; the delay keeps pushes from firing while you're at the desk.
- A 10 s cooldown per pane, the same as `notify::COOLDOWN`.
- Sent with `ureq` (already a dependency, `update.rs:57`) in `spawn_blocking` with a 5 s timeout. Failures are only logged (`tracing::warn!`). The daemon must not panic.
- **Click URL** = the current `WebStatus.url` + `#pane=<id>`, read from `WebControl::subscribe()` (`web.rs:198`). There's no `Click` header while the page is off.
- Config `[push]`: `url` (required to enable, `http(s)://` only), `token` (optional, sent as `Authorization: Bearer`), `delay_s` (default 30, 0 = immediate). It lives in the config file only. No env var, no protocol change.
- Deep link: the page reads `#pane=<id>` once after the first render, opens that row, scrolls to it, then clears the hash with `history.replaceState`.

## Assumptions
- ⚠ ureq 3 with `default-features = false, features = ["rustls"]` still speaks plain `http://` (needed for self-hosted ntfy over Tailscale and for the test listener).
- The phone's ntfy app opens `Click` URLs in the browser that holds the paired cookie (true for the default browser).
- `PROTOCOL_VERSION` stays 23, since `ServerConfig` isn't a wire type.

## Touches
- `crates/octo-server/src/push.rs` (new), `crates/octo-server/src/lib.rs` (modify), `crates/octo-server/tests/attach.rs` (add `push: None` to 4 literals)
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs` (modify)
- `crates/octo-server/src/web/index.html`, `crates/octo-server/src/web.rs` (test only)
- `README.md`, `docs/decisions/0058-push-notifications.md` (new)

## Risks
- The topic URL is the secret: on ntfy.sh anyone who guesses the topic name can read the pushes. The README must say to use a long random topic or self-host it.
- The click URL holds the Tailscale/LAN address, which goes through the ntfy server (an address, not a credential).
- If two different prompts share one `state_since` (ADR 0052), they get a single push. That's acceptable.
