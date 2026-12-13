# Tasks: help screen
Status: not started
Base: `crates/octo-tui/src/` (paths below are relative to it). Test: `cargo test -p octo-tui <name>`.

- [ ] 1. Add `Command::Help` (key `?`, label `help`, title `Show all keys`) to the "View & session" group
  - edit: `commands.rs` | read: `commands.rs:6-36`, `commands.rs:60-145`, `commands.rs:149-246`
  - contract: `Command::from_key('?') == Some(Command::Help)`; no other command uses `?`
  - done: `cargo test -p octo-tui commands`

- [ ] 2. Build the help content in a new module
  - edit: `help.rs` (new), `lib.rs` (`mod help;`) | read: `view.rs:2060-2088` (how `key_column` walks `Entry`)
  - contract: `pub struct Section { pub title: &'static str, pub rows: Vec<(String, &'static str)> }`; `pub fn sections(prefix: &Prefix, review: bool) -> Vec<Section>`. Prefix rows are `"{prefix} {key}"` from `GROUPS`; then the static Normal, Scroll, Diff, Overview, Review and Mouse sections, taking keys from `on_key_scroll` (`app.rs:2934-2974`), `on_key_diff` and `on_key_overview`
  - done: `cargo test -p octo-tui help::` (tests: every `Command::all(true)` appears once; the prefix label is used)

- [ ] 3. Add `Mode::Help { scroll }`, the run_command arm and the key handler
  - edit: `app.rs` | read: `app.rs:136-182`, `app.rs:2165-2191`, `app.rs:1388-1404`, `app.rs:3223-3230`
  - contract: `Command::Help` → `Mode::Help { scroll: 0 }`; `on_key_help(key, scroll)` copies the `on_key_pr_preview` key set, plus `?` closes; scroll saturates at 0 (upper clamp done at draw)
  - done: `cargo test -p octo-tui help_` (tests next to `prefix_commands`, `app.rs:4214`: prefix `?` opens; `j` scrolls; `Esc` closes)

- [ ] 4. Keep the server version and draw the overlay
  - edit: `app.rs` (store `Welcome.server_version` in `App::new`, `app.rs:666-700`), `view.rs` | read: `view.rs:468-553`, `view.rs:629-646`, `view.rs:680-690`, `view.rs:2799-2868` (palette area and draw)
  - contract: `fn draw_help(f, app, scroll)` via `overlay_block`; `fn help_area(screen) -> Rect` (≤96 wide, above the status line); two columns when inner width ≥ 72; keycap helper `fn keycap(key, theme) -> Span`; footer `octo {CARGO_PKG_VERSION} · theme {name}`; `Mode::Help` added to `fades_background`; scroll is clamped to `content − visible`
  - done: `cargo test -p octo-tui help_screen` (with `screen()`, `view.rs:3073`: shows a group title, `? ` keycap, version; at 40x12 it doesn't panic and scrolls)

- [ ] 5. Mouse support, badge and hint
  - edit: `view.rs` (`Target::HelpOutside`, `hit` near `view.rs:253`), `app.rs` (`on_mouse`, near `app.rs:2567`; the wheel scrolls), `status.rs` (`mode_badge` `status.rs:72-140`: `"HELP"`; hint arm in `draw`, near `status.rs:318`)
  - contract: a click outside `help_area` → `Mode::Normal`; the wheel moves `scroll` by 3
  - done: `cargo test -p octo-tui status_badge_names_every_mode && cargo test -p octo-tui help_`

- [ ] 6. Verify
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`

## Fresh session
- [ ] 7. Write `docs/decisions/0045-help-screen.md` from `git diff` + `PLAN.md`; add `?` to README `## Keys` (`README.md:154-179`)
  - done: records the shipped behavior and any deviations from `PLAN.md`; the README table lists `? Help`
