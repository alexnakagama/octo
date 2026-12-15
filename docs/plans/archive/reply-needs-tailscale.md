Status: done 2026-12-15
# Replies only over Tailscale or loopback
**Goal:** With `[web] reply = true`, the daemon refuses to serve the phone page on a bind the local network can reach (a café Wi-Fi, say), unless `allow_lan_reply = true` says so explicitly.
**ADR:** amends `docs/decisions/0052-phone-reply.md`, `0053-tailscale-phone-view.md`; new `0054`.

## Decisions
- Refuse to start, not "serve read-only": nothing is served, and `WebStatus.error` says why (user's choice).
- Safe binds: `WebBind::Tailscale`, and `WebBind::Ip(ip)` with `ip.is_loopback()` (127.0.0.1, ::1; the latter for a later `tailscale serve`). Any other IP, including a typed-in 100.x one, is refused.
- The check is a pure fn in `octo-server/src/web.rs`, called at the top of `WebControl::start`, so startup and the palette toggle both go through it. Config parsing only reads the flag; it does not reject.
- `allow_lan_reply` defaults to `false`; it's a new `[web]` key, not a new `WebBind` value.
- `alt_url` needs no new code: refused setups never reach `addresses`, and safe binds already give `alt = None`. With `allow_lan_reply = true` the user opted into the LAN, so the Wi-Fi URL stays.
- Default `bind` stays `0.0.0.0` (user's choice): read-only users on home Wi-Fi are unaffected.
- No protocol change: `WebStatus.error` already carries the message and the dialog already shows it (`octo-tui/src/view.rs:2089-2096`).

## Assumptions
- Error text: `replies need bind = "tailscale" or a loopback address; set allow_lan_reply = true to allow {bind}`.
- ⚠ An existing `reply = true` + default bind setup stops serving after the upgrade. Intended; the error and README say how to fix it.

## Touches
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs` (modify)
- `crates/octo-server/src/web.rs`, `crates/octo-server/tests/attach.rs` (modify)
- `README.md` (modify), `docs/decisions/0054-reply-needs-tailscale.md` (new)

## Risks
- With reply off and the page on, `0.0.0.0` still shows screens to the LAN. Out of scope, but worth stating in the README.
- `tailscale serve` + loopback is allowed but untested end to end; only the bind check covers it.
