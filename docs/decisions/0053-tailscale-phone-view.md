# ADR 0053: Tailscale-aware phone view

Status: Accepted (amended by [ADR 0054](0054-reply-needs-tailscale.md))
Date: 2026-12-15
Extends: [ADR 0051](0051-phone-view.md) (phone view),
[ADR 0052](0052-phone-reply.md) (phone reply)

## Context

The phone view only worked on the same Wi-Fi: the QR code held the LAN address. Away from
home, the user reaches the computer over Tailscale, and a listener on `0.0.0.0` is also
open to the local network, which is unwanted when `reply` is on.

## Decision

**Detect the Tailscale address** with `nix::ifaddrs::getifaddrs` (the `net` feature of
`nix`). The first IPv4 in 100.64.0.0/10 wins, and an interface named `tailscale*` or
`utun*` is preferred. No `tailscale` CLI, no `unsafe`, Linux and macOS. The choice is a
pure function, `pick_tailscale`, and any error gives no address.

**IP only**, no MagicDNS name.

**`[web] bind`** becomes `octo_server::WebBind { Ip(IpAddr), Tailscale }`; the config
accepts an IP address or `"tailscale"` (any case). The pure function `addresses` chooses
the listen address, the URL host, an alternative host and a warning:

| `bind` | Tailscale found | Listens on | `url` | `alt_url` |
|---|---|---|---|---|
| `0.0.0.0` | yes | `0.0.0.0` | Tailscale | LAN (none if equal to Tailscale) |
| `0.0.0.0` | no | `0.0.0.0` | LAN, as before | none |
| another IP | any | that IP | that IP | none |
| `"tailscale"` | yes | Tailscale IP only | Tailscale | none |
| `"tailscale"` | no | nothing | error `no Tailscale address found; is tailscale up?` | none |

**`WebStatus.alt_url`** (`Option<String>`) carries the other address. The phone-view
dialog shows it under `url` as a dim `on the same Wi-Fi:` line; the QR code encodes only
`url`, and `alt_url` is dropped first when space is short. `PROTOCOL_VERSION` goes from
21 to 22.

**`bind = "tailscale"` is strict.** It accepts only an interface named `tailscale*` or
`utun*`. The range 100.64.0.0/10 is also used by carrier-grade NAT, and an address of
that kind on another interface is reachable by the provider's other customers. With
`bind = "0.0.0.0"` the loose pick (any interface in the range, named ones first) only
chooses the URL, since the listener is open anyway.

The address is looked up every time the view starts, so turning it off and on picks up a
Tailscale connection that came up later.

## Consequences

- `bind = "0.0.0.0"` still listens on every interface, so the LAN can reach the page
  and `alt_url` carries the token across it in plain HTTP. Only `bind = "tailscale"`
  keeps the local network out.
- Every device on the tailnet, including shared-in ones, can reach the port unless
  Tailscale ACLs say otherwise. The token is the only other protection.
- An interface with a custom name finds no address under `bind = "tailscale"`; that
  fails closed.
- Older clients fail the version check against a new daemon; `octo kill-server` fixes it.
- `bind = "tailscale"` keeps the local network out, which matters most with `reply = true`.
  The page is still plain HTTP with the token in the URL; Tailscale encrypts the hop.
- Setting up Tailscale and keeping the computer awake is the user's job; the README says so.
- The Tailscale address is not refreshed while the view stays on.

## Checked

Unit tests cover `pick_tailscale`, `addresses`, the config parsing and the dialog. The musl
build and a real phone over Tailscale were not tried.
