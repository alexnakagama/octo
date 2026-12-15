# ADR 0055: Device pairing for the phone view

Status: Accepted
Date: 2026-12-15
Amends: [ADR 0051](0051-phone-view.md) (phone view),
[ADR 0052](0052-phone-reply.md) (phone reply)

## Context

The phone view was protected by one permanent token in every URL. It sat in the QR code,
the address bar, bookmarks and screenshots, could not be revoked without deleting a file,
and gave every holder the same power.

## Decision

**`?t=<token>` is retired.** `.web-token` is no longer read; old bookmarks get the "not
paired" page.

**Pairing.** `ClientMsg::WebPair { reply }` makes a 128-bit hex code, valid 2 minutes and
once; a new code replaces the old one. The QR code shows `http://<host>:<port>/pair?c=<code>`.
A valid code gets 303 to `/` with a cookie; a used or expired one gets a 403 page.
Closing Phone view sends `WebCancelPair`.

**Cookie.** `octo_<port>=<device token>; Path=/; HttpOnly; SameSite=Strict; Max-Age=2592000`.
The port is in the name because cookies ignore ports.

**Routes.** `GET /` (static HTML, no data) is served to everyone, so opening the app from
another app's link still works. `/api/*` needs a valid cookie, else 403, and the page then
shows "not paired".

**Permission** is chosen in the TUI when the code is made (`r`). A reply needs
`[web] reply` on and a device with reply; a read-only device gets 403 on the reply route
and `reply: false` in `/api/status`.

**Devices** are stored in `<session>.web-devices` (JSON, mode 0600, written to a temp file
and renamed). Each has an id, a name from the User-Agent (e.g. `Android · Chrome`), and
created and last-seen times. A device unseen for 30 days is dropped; `last_seen` is saved
at most once an hour. Tokens and codes are compared in constant time. `x` revokes one
device and `X` all, with no confirmation.

**Protocol 22 to 23.** `WebStatus.url` loses the token and gains `pair`, `devices` and
`reply`. New messages: `WebPair`, `WebCancelPair`, `WebRevoke { id }` (None = all).

## Consequences

- **Still plain HTTP.** The cookie can be read off the network like the token could.
  Pairing limits how long a leaked credential lasts and how far it reaches; Tailscale is
  what encrypts the connection.
- Device tokens are stored in plain text, like the old token.
- Upgrading breaks every bookmark and needs `octo kill-server`.
- Several TUI clients see the same pending code; whichever pairs first uses it.
- The code's deadline is shown in UTC, with no countdown.

## Checked

Automated tests cover the store, request parsing, cookie auth, read-only devices, the
TUI dialogs and a pair/revoke round trip over the socket. It was tried on a real phone
over Tailscale and worked; the individual checks (rescan fails, revoke, read-only) were
not itemized.
