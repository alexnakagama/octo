Status: done 2026-12-15
# Device pairing for the phone view
**Goal:** Replace the single permanent URL token with paired devices: a short-lived single-use code in the QR code, a per-device cookie, a device list with read/reply permission, and revoke-one/revoke-all in the TUI.   **ADR:** amends `docs/decisions/0051-phone-view.md`, `0052-phone-reply.md`; new ADR 0055 at the end

## Decisions
- **`?t=<token>` is retired** (user's choice). `.web-token` is no longer read; old bookmarks get the "not paired" page.
- **Pairing:** `ClientMsg::WebPair { reply }` makes a 128-bit hex code that is valid 2 minutes and works once. A new code replaces the old one. The QR code shows `http://<host>:<port>/pair?c=<code>`. `GET /pair` with a valid code answers 303 to `/` with `Set-Cookie`; a used or expired code gets a 403 HTML page saying to scan again.
- **Cookie:** `octo_<port>=<device token>; Path=/; HttpOnly; SameSite=Strict; Max-Age=2592000`. The port goes in the name because cookies ignore ports, so two sessions on one host would otherwise collide.
- **`GET /` (static HTML, no data) is served without a cookie.** The API routes need it. This avoids SameSite=Strict dropping the cookie when the app is opened from another app's link. When `/api/status` returns 403, the page shows "not paired".
- **Permission is chosen in the TUI** (user's choice): `r` in Phone view switches the next code between read-only and reply. Reply works only if `[web] reply` is on AND the device has reply. If the device is read-only, the reply route returns 403 and `/api/status` `reply` is false.
- **Expiry:** a device unseen for 30 days is dropped when the file loads and when it's checked (user's choice). `last_seen` is written to disk at most once an hour.
- **Name** comes from the User-Agent, e.g. `Android · Chrome` (user's choice), plus an 8-hex id.
- **Store:** `<session>.web-devices`, JSON via `serde_json`, mode 0600, written to a temp file and renamed into place. Device tokens are stored in plain text, like the current token (no hashing crate). Tokens and codes are compared in constant time (`token_ok`, `web.rs:507`).
- **Shared state:** `Arc<Mutex<Devices>>` (locked with `sync::lock`), owned by `WebControl` and given to `accept`. Redeeming a code updates the status through `watch::Sender::send_modify` (sender in an `Arc`).
- **Protocol 22 → 23:** `WebStatus.url` loses the token. It gains `pair: Option<WebPairCode>`, `devices: Vec<WebDevice>` and `reply: bool`. New messages: `WebPair { reply }`, `WebCancelPair`, `WebRevoke { id: Option<String> }` (None revokes all). Each is answered like `SetWeb`.

## Assumptions
- The 2-minute expiry is shown as a deadline computed when the dialog is drawn; there is no countdown timer.
- Closing Phone view sends `WebCancelPair`, so no code stays valid behind a closed dialog.
- Revoke-all needs no confirmation; re-pairing takes seconds.
- ⚠ The old `.web-token` file is left on disk, unused; the README says it can be deleted.

## Touches
- `crates/octo-protocol/src/{lib.rs,messages.rs,paths.rs}`
- `crates/octo-server/src/{web.rs,lib.rs,connection.rs}`, `crates/octo-server/src/web/devices.rs` (new), `crates/octo-server/src/web/index.html`, `crates/octo-server/tests/attach.rs`
- `crates/octo/src/main.rs`
- `crates/octo-tui/src/{app.rs,view.rs,status.rs}`
- `README.md`, `docs/decisions/0051-phone-view.md`, `0052-phone-reply.md`, `0055-device-pairing.md` (new)

## Risks
- ⚠ **Still plain HTTP.** The cookie can be read off the network just like the token can today. Pairing limits how long a leaked credential lasts and how far it reaches; Tailscale is still what encrypts the connection. The ADR must say this.
- Upgrading breaks every bookmark and needs `octo kill-server` (protocol bump).
- The QR code now carries a 32-hex code instead of a 32-hex token, so it's the same size and fits the same terminals.
- Several TUI clients all see the same pending code (status is broadcast); whichever pairs first uses it.
