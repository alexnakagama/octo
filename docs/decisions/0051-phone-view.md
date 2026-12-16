# ADR 0051: Phone view

Status: Accepted. Amended by [ADR 0052](0052-phone-reply.md),
[ADR 0053](0053-tailscale-phone-view.md) and
[ADR 0055](0055-device-pairing.md) (the `?t=` token and the routes below
are replaced by paired devices), [ADR 0056](0056-phone-screen-view.md)
(the tail is styled JSON; adds a diff route) and
[ADR 0057](0057-phone-menu-choice.md) (the status carries an agent's menu).
Extended by [ADR 0062](0062-phone-spawn.md) (the page can start agents).
Extended by [ADR 0058](0058-push-notifications.md) (the page opens at `#pane=<id>`).
Amended by [ADR 0059](0059-phone-live-updates.md) (the status is pushed over an event
stream; polling is the fallback).
Date: 2026-12-14
Extends: [ADR 0001](0001-process-architecture.md) (client/server),
[ADR 0009](0009-config-file.md) (config file),
[ADR 0031](0031-command-palette.md) (command palette)

## Context

Agents keep running in the daemon while the user is away from the terminal, and the only
way to see which one is waiting was to be at that terminal (or to get a desktop
notification there). We want to check them from a phone on the same network.

## Decision

The daemon serves a small, **read-only** web page over plain HTTP, protected by a secret
token. It is **off by default**. [ADR 0052](0052-phone-reply.md) lets it reply to
agents when `[web] reply` is on.

**The daemon serves it**, on a TCP listener in `octo-server` next to the Unix socket. It
reads `Engine::panes()`, `workspaces()` and `capture()`, so the engine stays free of
sockets and `octo-tui` still never depends on `octo-core`.

**Hand-rolled HTTP/1.1, no server dependency.** Only the request line is read, only `GET`
is accepted, and every connection closes after one response.

| Route | Answer |
|---|---|
| `GET /?t=<token>` | The page, one self-contained HTML file built into the binary |
| `GET /api/status?t=<token>` | JSON: workspaces, and each pane's state, activity, todos, branch and PR |
| `GET /api/panes/<id>/tail?t=<token>` | The last 300 lines of the pane's history and screen, as text |

A missing or wrong token gets 403, an unknown path or pane 404, another method 405 and a
malformed or oversized request 400. A request head is limited to 8 KiB, a connection to
5 seconds, and 16 are served at once; the rest wait to be accepted. Responses carry
`Cache-Control: no-store`, `Referrer-Policy: no-referrer` and
`X-Content-Type-Options: nosniff`.

**The token** is 128 random bits from `/dev/urandom`, hex-encoded, in
`<session>.web-token` next to the saved panes, mode 0600. It is kept, so a phone's
bookmark survives daemon restarts. Comparing it takes a time that depends only on its
length.

**The page** polls `/api/status` every 2 s and stops while the tab is hidden. Agents are
grouped by workspace, those waiting first. Tapping one shows its screen tail. All dynamic
text is set with `textContent`, so terminal output can't inject HTML.

**Config.** `[web]` takes `enabled` (default `false`), `bind` (default `0.0.0.0`, must be
an IP address) and `port` (default 7878, 0 picks a free one). The advertised URL uses
`bind`, or, when that is the unspecified address, the LAN address: the local address of a
UDP socket connected to `192.0.2.1`, which sends nothing.

**Turning it on at runtime.** "Phone view" in the palette (prefix `W`) shows the state,
the URL and a QR code; `t` turns the page on or off. This isn't written to the config, so
a restarted daemon follows `enabled` again. While the page is served, the status line
shows `web`.

**Protocol** goes from 20 to 21: `ClientMsg::SetWeb { enabled }` and
`ServerMsg::Web(WebStatus { enabled, url, error })`. The daemon sends the status to a
client when it attaches and when it changes. An attached client's `SetWeb` is answered
with `Web`, then `Ok`.

**QR code.** `qrcode` (without default features) is a new dependency of `octo-tui` only.
It is drawn with half blocks, black on white whatever the theme. On a screen too small
for the whole code, only the URL is shown, wrapped if needed.

## Security

- **Plain HTTP.** Nothing is encrypted. Anyone who can read the network's traffic can
  take the token and everything the page shows. Use it only on a network you trust, or
  over an encrypted one such as Tailscale, ideally with `bind` set to that address.
- **The token is in the URL.** It stays in the phone's browser history and bookmarks, and
  is visible on screen (URL and QR code) while the overlay is open, so it can leak
  through a screenshot or screen share.
- **With `reply` on, the token is write access** (off by default,
  [ADR 0052](0052-phone-reply.md)). Whoever holds it can type into agents and approve
  their permission prompts, so they can run commands as you.
- **Read-only is not harmless.** Screen tails and activity lines can contain secrets. The
  token gives access to every pane of the session, in all workspaces.
- **The default `bind` listens on every interface**, not only the LAN one.
- **Availability.** There is no rate limit. Anyone who can reach the port can hold all 16
  connections, 5 seconds at a time, and delay the page.
- **Revoking.** The token doesn't expire. To replace it, delete the `.web-token` file,
  then turn the page off and on (or restart the daemon). `kill-server --forget` keeps it.

## Consequences

- With the page on, the daemon accepts connections from other machines, which it never
  did before.
- One port per session: a second session with the same port fails to listen, and the
  overlay shows the error. So does any other bind or token file failure.
- If no LAN address is found, the URL holds the bind address and the overlay says to use
  the computer's own.
- Only one address is advertised. On a machine with several (a VPN, say), it may not be
  the one the phone can reach.
- The QR code's quiet zone is 2 modules, not the 4 the QR standard asks for, to save
  rows. A scanner could have trouble with it.
- There is no CLI command for the URL, and the page can't answer or control an agent
  unless `reply` is on ([ADR 0052](0052-phone-reply.md)).
