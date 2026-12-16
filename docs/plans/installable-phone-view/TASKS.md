# Tasks: installable phone view
Status: not started

- [ ] 1. Draw the icon and generate the PNGs
  - edit: `crates/octo-server/src/web/icon.svg` (new), `icon-192.png`, `icon-512.png`, `icon-maskable-512.png`, `apple-touch-icon.png` (new, generated)
  - read: header `<svg>` in `crates/octo-server/src/web/index.html:159` (glyph paths to reuse)
  - contract: square `viewBox`, full `#0d1428` background (no transparency: iOS fills transparency with black). Maskable version keeps the glyph inside the center 80%. Generate with `magick -background none icon.svg -resize NxN out.png`. Put the exact commands in an XML comment at the top of `icon.svg`.
  - done: `magick identify crates/octo-server/src/web/*.png` shows 192, 512, 512 and 180 squares

- [ ] 2. Write the manifest
  - edit: `crates/octo-server/src/web/manifest.webmanifest` (new)
  - contract: `name`/`short_name` "octo", `id` "/", `start_url` "/", `scope` "/", `display` "standalone", `background_color` and `theme_color` `#0d1428`, `icons`: 192 and 512 (`purpose: "any"`) and maskable-512 (`purpose: "maskable"`), all `image/png`
  - done: `python3 -m json.tool crates/octo-server/src/web/manifest.webmanifest`

- [ ] 3. Serve the assets without auth and with caching (after: 1, 2)
  - edit: `crates/octo-server/src/web.rs`
  - read: `web.rs:28-34` (`PAGE`), `617-631` (`enum Route`), `685-696` (path match, method check), `1048-1075` (`response`), `1117-1162` (`answer`: Page arm, auth gate, 404 arm)
  - contract: `const ASSETS: [(&str /*path*/, &str /*ctype*/, &[u8]); 5]` with `include_bytes!`. `Route::Asset(usize)` (index into `ASSETS`) is matched before `act_route`. `answer` returns it before the cookie gate, as it does `Route::Page`, and the post-gate `Route::Page | Route::Pair | Route::Act(_)` arm also takes `Route::Asset(_)`. Move the cache header into a parameter of a shared head builder: `response()` stays `no-store` and its signature doesn't change. New `fn asset_response(ctype: &str, body: &[u8]) -> Vec<u8>` sends `Cache-Control: public, max-age=86400`. Manifest ctype `application/manifest+json`, icons `image/png`.
  - tests (in `mod tests`, next to `parses_the_three_routes` at 1345 and `pairs_once_then_serves_by_cookie` at 1950): `parses_the_asset_routes`, `assets_need_no_cookie` (200, ctype, cache header, body == bytes), `manifest_is_valid_json` (serde_json: `start_url == "/"`, `display == "standalone"`, every icon `src` is in `ASSETS`), POST to an asset → 405, `/icon-9.png` → 404
  - done: `cargo test -p octo-server web::`

--- session cut: server -> page ---

- [ ] 4. Link the manifest and make the page fit full-screen
  - edit: `crates/octo-server/src/web/index.html`
  - read: `index.html:1-30` (head, `:root`, `body`), `index.html:29` (`header` rule)
  - contract: add `<link rel="manifest" href="/manifest.webmanifest">`, `<link rel="apple-touch-icon" href="/apple-touch-icon.png">`, `<link rel="icon" type="image/png" href="/icon-192.png">`, `apple-mobile-web-app-capable` and `mobile-web-app-capable` = yes, `apple-mobile-web-app-title` = octo, `apple-mobile-web-app-status-bar-style` = black-translucent. Viewport gets `viewport-fit=cover`. `header` padding-top becomes `calc(14px + env(safe-area-inset-top))`, and `body` gets left/right `env(safe-area-inset-*)`. The sticky `#banner` `top` clears the inset.
  - done: `cargo test -p octo-server web::page_sends_no_token` (extend it to assert the manifest and apple-touch-icon links are in `PAGE`)

- [ ] 5. Explain unpaired in the installed app
  - edit: `crates/octo-server/src/web/index.html`
  - read: `index.html:730-745` (`poll`, unpaired banner)
  - contract: `const installed = matchMedia("(display-mode: standalone)").matches || navigator.standalone === true`. When unpaired and `installed`, the banner reads "This app isn't paired. Pair in Safari or Chrome first (prefix W, scan the code), then add it to the home screen again." Otherwise the text stays as it is.
  - done: `cargo test -p octo-server web::page_sends_no_token` (assert the standalone check is in `PAGE`). Then try it by hand: `cargo run -p octo -- --session pwa server` with `[web] enabled`, open it on a phone, Add to Home Screen, and check the icon and full-screen launch. Stop it with `octo --session pwa kill-server`.

## Fresh session
- [ ] 6. Document it
  - edit: `README.md` (phone view section: "Add to Home Screen", pair first, Android needs HTTPS such as `tailscale serve`), `docs/architecture.md` (asset routes), `docs/decisions/0063-installable-phone-view.md` (new, from `git diff` + `PLAN.md`), `docs/decisions/0051-phone-view.md` (add "Extended by ADR 0063" to the header)
  - done: the ADR records the shipped behavior and any differences from `PLAN.md`. Verify passes: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
