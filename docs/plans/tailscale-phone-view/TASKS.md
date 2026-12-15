# Tasks: Tailscale-aware phone view
Status: not started

- [ ] 1. Detect the Tailscale address
  - edit: `Cargo.toml:21` (add `"net"` to nix features), `crates/octo-server/Cargo.toml` (add `nix.workspace = true`), `crates/octo-server/src/web.rs` | read: `crates/octo-server/src/web.rs:255-262` (`lan_ip`, the pattern to copy)
  - contract: `fn pick_tailscale<'a>(addrs: impl IntoIterator<Item = (&'a str, Ipv4Addr)>) -> Option<Ipv4Addr>`. It returns the first address in 100.64.0.0/10, preferring names `tailscale*`/`utun*`. `fn tailscale_ip() -> Option<IpAddr>` wraps `getifaddrs`, and any error gives `None`.
  - tests: a 100.x address on `tailscale0` wins over one on `eth0`; 100.128.0.1 and 192.168.x are ignored; no addresses gives `None`
  - done: `cargo test -p octo-server web::tests::pick_tailscale`

- [ ] 2. Add `WebStatus.alt_url` and bump the protocol
  - edit: `crates/octo-protocol/src/messages.rs:593-601`, `crates/octo-protocol/src/lib.rs:17` (21 → 22), `crates/octo-server/src/web.rs:115,159` (add `alt_url: None`)
  - contract: `pub alt_url: Option<String>`, documented as "Another address that also works, such as the LAN one when `url` is the Tailscale one"
  - done: `cargo build -p octo-server`

- [ ] 3. Add `WebBind` and choose the addresses in `start()`
  - edit: `crates/octo-server/src/web.rs:41-51,133-165`, `crates/octo-server/src/lib.rs:11` (re-export) | read: `crates/octo-server/src/web.rs:600-660` (test helpers)
  - contract: `pub enum WebBind { Ip(IpAddr), Tailscale }`, with `WebConfig.bind: WebBind`. The pure function `fn addresses(bind: &WebBind, tailscale: Option<IpAddr>, lan: Option<IpAddr>) -> Result<(IpAddr /*listen*/, IpAddr /*url host*/, Option<IpAddr> /*alt host*/, Option<String> /*warning*/), String>` does the choosing, and `start()` calls it with `tailscale_ip()` and `lan_ip()`. For the rules, see the Decisions in PLAN.md. Keep the existing "no LAN address found" warning when neither address exists.
  - tests: `addresses` for unspecified bind with and without Tailscale, Tailscale equal to LAN, explicit IP, and `Tailscale` with none found (an error); update `control()` (~605) to use `WebBind::Ip`
  - done: `cargo test -p octo-server web`

--- session cut: server -> config + tui ---

- [ ] 4. Accept `bind = "tailscale"` in the config
  - edit: `crates/octo/src/config.rs:40-60,303-315,375-398`, `crates/octo/src/main.rs:508-512`
  - contract: `Web.bind: octo_server::WebBind`. `"tailscale"` (case-insensitive) maps to `Tailscale`, anything else is parsed as `Ip(..)`, and the error becomes "expected an IP address or `tailscale`"
  - done: `cargo test -p octo config`

- [ ] 5. Show `alt_url` in the phone-view dialog
  - edit: `crates/octo-tui/src/view.rs:2066-2135,3300-3345`, `crates/octo-tui/src/app.rs:4405`, `crates/octo-tui/src/status.rs:984` (test literals: `alt_url: None`)
  - contract: below `url`, when `alt_url` is set, show a dim line `on the same Wi-Fi:` followed by the wrapped `alt_url`. The QR code still encodes only `url`. Don't hide the QR code when the extra lines leave too little room; drop `alt_url` first.
  - done: `cargo test -p octo-tui phone_view`

- [ ] 6. Run the full check
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`

## Fresh session
- [ ] 7. Docs: in `README.md:259-286`, document `bind = "tailscale"` and add a short "Away from home" how-to (install Tailscale on the PC and phone, `tailscale up`, keep the PC awake, prefer `bind = "tailscale"` with `reply = true`). Add an "Amended by 0053" note to `docs/decisions/0051-phone-view.md`.
  - done: the README example parses (`cargo test -p octo config` still passes)
- [ ] 8. Write `docs/decisions/0053-tailscale-phone-view.md` from `git diff` and `PLAN.md`
  - done: records the shipped behavior and any differences from `PLAN.md`
