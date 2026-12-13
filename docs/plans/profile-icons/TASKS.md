# Tasks: profile icons
Status: not started

- [ ] 1. Add `profile` to `PaneInfo`, bump the protocol, and fill it in on spawn
  - edit: `crates/octo-protocol/src/messages.rs:315-347`, `crates/octo-protocol/src/lib.rs:16`, `crates/octo-core/src/engine.rs:624`
  - read: `crates/octo-core/src/engine.rs:340-350` (`req.profile`), `crates/octo-core/src/engine.rs:654`
  - contract: `pub profile: String` (doc: "Agent profile the pane was spawned from"), placed after `name`; `PROTOCOL_VERSION = 17`; engine sets `profile: req.profile.clone()`. Restored panes go through the same spawn path, so they get `SavedPane.profile`.
  - done: `cargo test -p octo-protocol && cargo test -p octo-core engine`

- [ ] 2. Add `profile` to every test `PaneInfo` literal (after: 1)
  - edit: `crates/octo-protocol/src/messages.rs:675`, `crates/octo-server/src/notify.rs:192,262`, `crates/octo/src/main.rs:791` (literals in `octo-tui` are fixed in task 4)
  - contract: `profile: "shell".into()` unless the test is about Claude
  - done: `cargo test -p octo-server -p octo -p octo-protocol`

--- session cut: protocol/core -> tui ---

- [ ] 3. Create the icon set
  - edit: `crates/octo-tui/src/icons.rs` (new), `crates/octo-tui/src/lib.rs` (`pub mod icons`; re-export)
  - read: `crates/octo-tui/src/theme.rs:8-46,82` (`Theme` fields, `rgb`)
  - contract: `pub enum IconStyle { Unicode, Off }`; `pub struct ProfileIcon { pub glyph: String, pub color: Option<Color> }`; `#[derive(Default)] pub struct IconSet { pub style: IconStyle, pub overrides: Vec<(String, ProfileIcon)> }`; `impl IconSet { pub fn for_profile(&self, profile: &str, theme: &Theme) -> Option<(String, Color)> }`. It returns `None` when the style is `Off`; an override beats the built-in default; an unknown profile gets `›` muted; a `None` colour resolves to `theme.text` for codex and `theme.muted` for others.
  - done: `cargo test -p octo-tui icons` (unit tests: defaults, override, off, unknown profile, theme fallback)

- [ ] 4. Thread the icon set into `App` and fix the TUI test literals (after: 1, 3)
  - edit: `crates/octo-tui/src/lib.rs:57-70,142`, `crates/octo-tui/src/app.rs:658,720` (+ literals at 3445, 3475, 4041, 4066, 4310, 4917), `crates/octo-tui/src/status.rs:514`
  - contract: `TuiOptions.icons: IconSet`; `App.icons: IconSet`, default `IconSet::default()` (Unicode, no overrides); `app.icons = opts.icons;` next to `nerd_font`
  - done: `cargo test -p octo-tui status`

- [ ] 5. Draw the icon before the name (after: 4)
  - edit: `crates/octo-tui/src/view.rs` (`sidebar_entry` 1160, `grouped_entry` 1202, `draw_pane` 1347, `draw_overview_list` 2380, `draw_card` 2460; test literals 2808, 2857, 4502)
  - read: `crates/octo-tui/src/view.rs:340-348` (`sidebar_glyph`), `crates/octo-tui/src/view.rs:768` (`display_name`)
  - contract: a helper `fn profile_icon(app: &App, info: &PaneInfo) -> Option<Span<'static>>` returns `"{glyph} "` styled with the colour; it is placed after the state glyph's span and before the name, and the name's width budget shrinks by its width. Nothing changes when `None` is returned.
  - done: `cargo test -p octo-tui sidebar && cargo test -p octo-tui overview`, plus a new test `sidebar_shows_the_profile_icon` (claude pane → `✻` cell with fg `rgb(0xD97757)`) and an `icons = off` test asserting the layout is unchanged

--- session cut: tui -> binary/config ---

- [ ] 6. Parse `icons` and `[[icon]]` in config and pass them to the TUI (after: 3)
  - edit: `crates/octo/src/config.rs` (`Config` 14-31, `Default` 33-47, `RawConfig` 50-67, new `RawIcon`, `parse` 180-236), `crates/octo/src/main.rs:443`
  - contract: `Config.icons: octo_tui::IconSet`; `RawConfig.icons: Option<String>`, where values other than `"unicode"`/`"off"` give an error listing both; `#[serde(default, rename = "icon")] icon: Vec<RawIcon>` with `RawIcon { profile: String, glyph: String, color: Option<String> }` and `deny_unknown_fields`; `color` must be `#rrggbb` (error otherwise); `glyph` must be non-empty; a duplicate `profile` is rejected (mirror `duplicate_profile_names_are_rejected`, line 373). In `main.rs`, set `icons: config.icons` in the `TuiOptions` literal.
  - done: `cargo test -p octo config` (tests: defaults include unicode; override parsed; bad colour; bad style; duplicate)

- [ ] 7. Run Verify and try it by hand
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`; then `cargo run -p octo -- --session icons` with a claude pane and a shell pane, and `octo --session icons kill-server` afterwards

## Fresh session
- [ ] 8. Write `docs/decisions/0043-profile-icons.md` from `git diff` and `PLAN.md`; link it in `docs/architecture.md`; document `icons` / `[[icon]]` in the README's Configuration section
  - done: records the shipped behaviour and any deviations from `PLAN.md`
