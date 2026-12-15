# Tasks: replies only over Tailscale or loopback
Status: not started

- [ ] 1. Read `allow_lan_reply` from `[web]`
  - edit: `crates/octo/src/config.rs` | read: `crates/octo/src/config.rs:43-62`, `:111-117`, `:304-318`, tests `:362-410`
  - contract: `Web { .., pub allow_lan_reply: bool }` (default `false`); `RawWeb.allow_lan_reply: Option<bool>`; `parse_web` fills it
  - done: `cargo test -p octo the_web_section && cargo test -p octo empty_file_gives_the_defaults`

- [ ] 2. Refuse a LAN bind with replies, and wire the flag through
  - edit: `crates/octo-server/src/web.rs`, `crates/octo/src/main.rs`, `crates/octo-server/tests/attach.rs` | read: `crates/octo-server/src/web.rs:40-89`, `:169-206`; `crates/octo/src/main.rs:505-514`; `crates/octo-server/tests/attach.rs:41-47`
  - contract: `WebConfig { .., pub allow_lan_reply: bool }`; new `fn reply_bind(bind: &WebBind, reply: bool, allow_lan_reply: bool) -> Result<(), String>`: Ok when `!reply`, `allow_lan_reply`, `Tailscale`, or loopback IP; otherwise Err with the PLAN.md text. Called in `start()` right after the `config` line (web.rs:~170), before the token is loaded. Constructors at web.rs:~803 (`control`) and attach.rs:41 get `allow_lan_reply: false`; main.rs:508 takes `config.web.allow_lan_reply`.
  - unit test `reply_bind_*` next to `addresses_*` (web.rs:~668): unspecified, 192.168.x, 100.x refused; tailscale, 127.0.0.1, ::1 allowed; reply off and override allowed
  - done: `cargo test -p octo-server reply_bind`

- [ ] 3. Test that a refused setup serves nothing
  - edit: `crates/octo-server/src/web.rs` | read: `crates/octo-server/src/web.rs:888-897` (`a_taken_port_is_reported`), `control` at `:~802`
  - contract: test `replies_on_a_lan_bind_are_refused`: `WebConfig` with `bind = 0.0.0.0`, `reply = true`, `port = 0`; `set(true)` gives `enabled == false`, `url == None`, error contains `allow_lan_reply`. Give `control` a reply/bind parameter or build the config inline.
  - done: `cargo test -p octo-server replies_on_a_lan_bind`

- [ ] 4. Document it in the README
  - edit: `README.md` | read: `README.md:255-260`, `:284-309`
  - contract: example config gains `allow_lan_reply = false  # serve replies beyond tailscale/loopback`; the reply paragraph says replies need `bind = "tailscale"` (or loopback) and shows the error; café advice: keep the default, never set the override on a public network
  - done: `grep -n allow_lan_reply README.md`

## Fresh session
- [ ] 5. Write `docs/decisions/0054-reply-needs-tailscale.md` from `git diff` + `PLAN.md`; add "Amended by ADR 0054" to the Status lines of 0052 and 0053
  - done: records shipped behavior and deviations from `PLAN.md`; Verify passes (`cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`)
