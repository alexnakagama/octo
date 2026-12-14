Status: done 2026-12-14
# Phone view (read-only web status page)
**Goal:** Check agents from a phone. The daemon serves a small, read-only HTTP page on the LAN, protected by a secret token. The TUI shows the URL and a QR code and can turn the page on or off.   **ADR:** 0051

## Decisions
- **Daemon serves it.** It's a new TCP listener in `octo-server`, next to the Unix socket. It reads `Engine::panes()`, `workspaces()` and `capture()` directly. The engine stays socket-free, and `octo-tui` still never touches `octo-core`.
- **Hand-rolled HTTP/1.1, GET only, no new server dependency.** There are three routes and every connection closes after one response. hyper/axum would be far more than this needs.
- **Routes:** `GET /?t=<token>` serves the page (`include_str!`). `GET /api/status?t=` returns JSON for panes and workspaces. `GET /api/panes/<id>/tail?t=` returns the last 30 screen lines. A bad or missing token gets 403; anything else gets 404 or 405.
- **Token:** 128 bits from `/dev/urandom`, hex-encoded. It's stored with mode 0600 at `paths::web_token_path(session)` so a phone bookmark survives daemon restarts. The token is compared in constant time.
- **Bind:** config `bind` (default `0.0.0.0`) and `port` (default 7878). The advertised URL uses the LAN IP, found with the UDP-connect trick (no packet is sent).
- **Updates:** the page polls `/api/status` every 2s and stops while the tab is hidden. All text goes in with `textContent`, so terminal output can't inject HTML.
- **Enable:** `[web] enabled` starts the page with the daemon. At runtime, the palette's "Phone view" overlay shows a QR code and the URL, and toggles the page with `ClientMsg::SetWeb`. State reaches attached clients as `ServerMsg::Web(WebStatus)` through a `watch` channel, copying the update-notice pattern (ADR 0050).
- **Protocol** 20 → 21 for the new messages.

## Assumptions
- ⚠ Plain HTTP on a trusted LAN or Tailscale is acceptable. The token travels in the URL, so anyone sniffing the Wi-Fi could read it. The page is read-only, but screen tails can contain secrets.
- One port per session. If two sessions are both enabled, the second fails to bind and shows the error in the overlay. It doesn't panic.
- The `qrcode` crate (`default-features = false`), added only to `octo-tui`, is an acceptable new dependency.
- No `octo web` CLI command for now. You get the URL from the palette.

## Touches
- `crates/octo-protocol/src/{messages.rs,lib.rs,paths.rs}` (modify)
- `crates/octo-server/src/web.rs` (new), `crates/octo-server/src/web/index.html` (new), `crates/octo-server/src/{lib.rs,connection.rs}` (modify), `crates/octo-server/tests/attach.rs` (tests)
- `crates/octo/src/{config.rs,main.rs}` (modify)
- `crates/octo-tui/Cargo.toml`, `src/{app.rs,commands.rs,view.rs,status.rs}` (modify), `src/phone.rs` (new)

## Risks
- The hand-rolled parser has to bound everything: an 8 KiB request head, a 5s read timeout and a cap on concurrent connections (16). Without those, a stuck client could tie up tasks.
- `Engine` uses std mutexes. Calls are short, as in `connection::handle`, but never hold a lock across an `.await`.
- LAN IP detection can fail with no route or on VPN-only hosts. In that case, fall back to the bind address and say so in the overlay.
- The QR code for a ~60-character URL needs about 33 modules, which is roughly 17 rows with half-blocks. Very small terminals have to show only the URL.
