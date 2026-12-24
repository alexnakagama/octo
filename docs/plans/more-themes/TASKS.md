# Tasks: more themes
Status: not started

Hex values, in `Theme` field order: base text muted tab border accent on_accent status_bg surface selection surface_focused starting working waiting idle ok error warn.
Syntax, in `SyntaxColors` field order: keyword string comment number kind function.

- [ ] 1. Make the picker test independent of the number of presets
  - edit: `crates/octo-tui/src/view.rs` (test `theme_menu_lists_every_preset_with_its_swatches`) | read: `crates/octo-tui/src/view.rs:6952-6981`
  - contract: screen height 12 → `Theme::presets().len() as u16 + 3`; the status line is its last row, not row 11
  - done: `cargo test -p octo-tui theme_menu`
- [ ] 2. Add the four dark presets
  - edit: `crates/octo-tui/src/theme.rs` | read: `crates/octo-tui/src/theme.rs:86-97`, `:305-335`
  - contract: `PRESETS: [Preset; 10]`; `fn rose_pine()`, `fn nord()`, `fn kanagawa()`, `fn everforest_dark()`, each `-> Theme`
  - rose-pine: 191724 e0def4 6e6a86 908caa 403d52 c4a7e7 191724 12101a 1f1d2e 26233a 403d52 31748f f6c177 ebbcba 6e6a86 9ccfd8 eb6f92 f6c177
    - syntax: c4a7e7 f6c177 b2b0c4 ebbcba 9ccfd8 ebbcba
  - nord: 2e3440 d8dee9 7b88a1 aeb7c7 4c566a 88c0d0 242933 242933 292e39 3b4252 434c5e 81a1c1 ebcb8b b48ead 616e88 a3be8c bf616a d08770
    - syntax: bccdde bed1ad c6cbd7 d9c5d5 b2d1d0 a8d1dd
  - kanagawa: 1f1f28 dcd7ba 727169 c8c093 54546d 7e9cd8 16161d 16161d 1a1a22 2a2a37 363646 7fb4ca e6c384 957fb8 727169 98bb6c e46876 ffa066
    - syntax: baacd1 9bbd70 b3b2ae dea1b5 93b9b1 9ab2e1
  - everforest-dark: 2d353b d6cab0 859289 9da9a0 475258 a7c080 232a2e 232a2e 272e33 3d484d 475258 7fbbb3 dbbc7f d699b6 7a8478 a7c080 e67e80 e69875
    - syntax: f3bfc0 c0d2a4 c7cdc9 e6c1d2 e2c997 acd5b6
  - done: `cargo test -p octo-tui theme`
- [ ] 3. Add the light preset, listed right after `rose-pine`
  - edit: `crates/octo-tui/src/theme.rs`
  - contract: `PRESETS: [Preset; 11]`; `fn rose_pine_dawn() -> Theme`
  - rose-pine-dawn: faf4ed 575279 797593 797593 cecacd 907aa9 faf4ed ebe3da f2e9e1 dfdad9 cecacd 286983 b8761a c0645f 9893a5 56949f b4637a b8761a
    - syntax: 655576 7c531c 5c5970 814e4c 396269 25627a
  - done: `cargo test -p octo-tui theme`
- [ ] 4. Update the docs and check by eye
  - edit: `README.md` (lines 103, 330-331), `docs/agents.md` (lines 659-662)
  - contract: "six themes" → "eleven themes"; both name lists include the new five, with `rose-pine-dawn` marked light
  - by eye: `cargo run -p octo -- --session themes`, prefix `t`, step through each with a diff open; then `cargo run -p octo -- --session themes kill-server`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
