# Installable phone view
**Goal:** Adding the phone page to the home screen gives an app with an octo icon that opens full-screen (no browser address bar).   **ADR:** extends `docs/decisions/0051-phone-view.md` (new ADR 0063 at the end)

## Decisions
- Use a web app manifest, PNG icons and iOS meta tags. No service worker: Chrome no longer requires one to install, and one needs a secure context we don't have.
- Embed the assets in the binary with `include_bytes!`/`include_str!`, like `PAGE` (`web.rs:32`), and serve them **without the device cookie**, like `Route::Page`. They reveal nothing about the session.
- Serve the assets with `Cache-Control: max-age=86400` instead of `no-store`, so the icon doesn't flicker or reload. The page and API keep `no-store`.
- Check the PNGs in, generated once with `magick` from a checked-in `icon.svg`. Don't add a build step or image crate.
- Icon: the header glyph (orange `>_` badge) on `#0d1428`. One plain version and one maskable version with ~20% safe padding.
- HTTPS is **out of scope** (user decision). iOS opens full-screen over HTTP; Android Chrome only does over HTTPS, so the docs point to `tailscale serve`.
- Pairing: **pair in Safari first, then Add to Home Screen** (user decision). The page changes only its unpaired banner when it runs as an installed app.

## Assumptions
- ⚠ iOS 17+ copies Safari's cookies into a home-screen app when it's added. If not, the installed app starts unpaired and the banner tells the user what to do.
- Paths: `/manifest.webmanifest`, `/icon-192.png`, `/icon-512.png`, `/icon-maskable-512.png`, `/apple-touch-icon.png` (180px). iOS also probes that last path at the root by itself.
- GET only. Any other method gets 405, through the existing method check (`web.rs:694-696`).

## Touches
- `crates/octo-server/src/web/icon.svg`, `icon-*.png`, `apple-touch-icon.png`, `manifest.webmanifest` (new)
- `crates/octo-server/src/web.rs` (Route, parse, answer, response headers, tests)
- `crates/octo-server/src/web/index.html` (head tags, safe-area padding, standalone banner)
- `README.md`, `docs/architecture.md`, `docs/decisions/0063-installable-phone-view.md` (new), `0051-phone-view.md` (header)

## Risks
- The cookie is per origin (host:port). An app installed from the LAN URL doesn't share a pairing with the Tailscale URL. The user picks one origin to install from.
- `viewport-fit=cover` with a `black-translucent` status bar puts content under the notch unless the header gets `env(safe-area-inset-top)` padding. Check on a real iPhone.
- The pairing cookie lasts 30 days (`Max-Age=2592000`), so the installed app needs re-pairing in Safari after that. This is existing behavior and isn't changed here.
