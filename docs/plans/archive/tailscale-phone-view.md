Status: done 2026-12-15

# Tailscale-aware phone view
**Goal:** Use the phone view away from home over Tailscale. The QR code points at this PC's Tailscale address, and `[web] bind = "tailscale"` listens only there.
**ADR:** extends [0051](../../decisions/0051-phone-view.md) and [0052](../../decisions/0052-phone-reply.md); new 0053 at the end.

## Decisions
- Detect Tailscale with `nix::ifaddrs::getifaddrs` (new `net` feature on the workspace `nix`). No need to run the `tailscale` CLI, no `unsafe`, and it works on Linux and macOS.
- A Tailscale address is the first IPv4 in 100.64.0.0/10. An interface whose name starts with `tailscale` (Linux) or `utun` (macOS) is preferred. The choice is a pure function, so it can be unit-tested.
- IP only, no MagicDNS name (user's choice).
- With `bind = 0.0.0.0` (the default): `url` uses Tailscale when it's found, and the new `WebStatus.alt_url` holds the LAN URL. Without Tailscale, `url` is the LAN URL as today and `alt_url` is `None`. When the two addresses are equal (exit node), `alt_url` is also `None`.
- `bind = "tailscale"`: listen on the Tailscale IP only, with no `alt_url`. With no Tailscale address, show the error `no Tailscale address found; is tailscale up?` and don't serve.
- The address is resolved each time `start()` runs. Turning the view off and on with `W`/`t` picks up a Tailscale connection that came up later.
- New enum `octo_server::WebBind { Ip(IpAddr), Tailscale }` replaces `bind: IpAddr` in `WebConfig` and in `config::Web`.
- Adding `alt_url` changes the postcard layout, so `PROTOCOL_VERSION` goes from 21 to 22.

## Assumptions
- `octo` already depends on `octo-server`, so `config.rs` can use `WebBind`.
- ⚠ The nix 0.32 API is `getifaddrs() -> Result<InterfaceAddressIterator>`, `InterfaceAddress { interface_name, address: Option<SockaddrStorage> }`, `SockaddrStorage::as_sockaddr_in()` and `SockaddrIn::ip() -> Ipv4Addr`. Check before writing task 1.
- ⚠ On a phone's mobile carrier, CGNAT also uses 100.64/10. On a PC that's rare, and the interface-name preference covers it.
- Setting up Tailscale (installing it and running `tailscale up` on the PC and phone) is the user's job. It's only documented.

## Touches
- `Cargo.toml`, `crates/octo-server/Cargo.toml`, `crates/octo-server/src/web.rs`, `crates/octo-server/src/lib.rs` (modify)
- `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` (modify)
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs` (modify)
- `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/status.rs` (modify)
- `README.md`, `docs/decisions/0051-phone-view.md` (modify), `docs/decisions/0053-tailscale-phone-view.md` (new)

## Risks
- `getifaddrs` isn't available in the musl static build under the `nix` cfg list. It's covered by `linux_android`, but check `cargo build --target x86_64-unknown-linux-musl` if the toolchain is installed.
- Older clients against a new daemon fail the version check. That's expected; `octo kill-server` fixes it.
