# ADR 0054: Replies only over Tailscale or loopback

Status: Accepted
Date: 2026-12-15
Amends: [ADR 0052](0052-phone-reply.md) (phone reply),
[ADR 0053](0053-tailscale-phone-view.md) (Tailscale-aware phone view)

## Context

With `reply = true` the phone page can type into agents. The default `bind = "0.0.0.0"`
also listens on the local network, so on a café Wi-Fi anyone who got the token URL
(plain HTTP) could drive the agents. ADR 0053 made `bind = "tailscale"` possible but left
it optional.

## Decision

**Refuse to start, don't serve read-only.** With `reply = true`, `WebControl::start`
calls the pure function `reply_bind(bind, reply, allow_lan_reply)` before loading the
token. Nothing is served and `WebStatus.error` says why:
`replies need bind = "tailscale" or a loopback address; set allow_lan_reply = true to allow {bind}`.
Startup and the palette toggle share this path. Config parsing only reads the flag.

**Safe binds:** `WebBind::Tailscale` and an IP for which `is_loopback()` holds (127.0.0.1,
`::1`, for a later `tailscale serve`). Any other IP is refused, including a typed-in
100.x address: only the strict `"tailscale"` bind proves the interface.

**`[web] allow_lan_reply`** (default `false`) overrides the check. It is a new key, not a
new `WebBind` value. With it set, `alt_url` (the Wi-Fi URL) stays, since the user chose
the LAN. With `reply = false` the check never applies.

**The default `bind` stays `0.0.0.0`**, so read-only users on a home network see no change.

No protocol change: `WebStatus.error` and the dialog already carried the message, so
`PROTOCOL_VERSION` stays 22.

## Consequences

- An existing `reply = true` setup with the default bind stops serving after the upgrade.
  The error and the README say to use `bind = "tailscale"` or set `allow_lan_reply = true`.
- With reply off and the page on, `0.0.0.0` still shows screens to the LAN. Out of scope;
  the README says so.
- Loopback with `tailscale serve` is allowed but only the bind check is tested, not the
  setup end to end.
- No deviations from the plan.
