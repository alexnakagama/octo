# Tasks: live theme picker
Status: not started

- [ ] 1. Write the theme to the config file
  - edit: `crates/octo/src/config.rs`, `crates/octo/Cargo.toml`, `Cargo.toml` | read: `crates/octo/src/config.rs:97-165`, `crates/octo-core/src/manifest.rs:108-132` (temp file + rename)
  - contract: `pub fn save_theme(path: &Path, name: &str) -> Result<()>` — changes only `theme`; creates a missing file and its directory
  - contract: errors leave the file untouched: unknown name, unparsable file, result rejected by `parse`
  - tests: `save_theme_*` for trailing comment kept, key added before `[[profile]]`, missing file, broken file, symlink kept, permissions kept
  - done: `cargo test -p octo save_theme`

--- session cut: octo -> octo-tui ---

- [ ] 2. List the presets and derive the drawn theme
  - edit: `crates/octo-tui/src/theme.rs`, `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` (also the one-line assignment at `crates/octo-tui/src/lib.rs:119`) | read: `crates/octo-tui/src/theme.rs:63-91`, `crates/octo-tui/src/app.rs:115-155`
  - contract: `Theme::presets() -> impl ExactSizeIterator<Item = (&'static str, Theme)>`, in `PRESETS` order
  - contract: `App.theme` becomes `pub saved_theme: Theme`; `Mode::ThemePick { selected: usize }` indexes the presets
  - contract: `App::theme(&self) -> Theme` — the selected preset in `ThemePick`, else `saved_theme`
  - note: add `ThemePick` arms where `match` needs them (`on_key`, `draw_status`); task 3 and 4 fill them in
  - done: `cargo test -p octo-tui theme`
- [ ] 3. Handle keys, mouse and saving
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` (`Target` only), `crates/octo-tui/src/lib.rs` | read: `crates/octo-tui/src/app.rs:871-895`, `:1248-1260`, `:1308-1328`, `:1536-1672`, `crates/octo-tui/src/lib.rs:166-190`
  - contract: prefix `t` opens on the preset equal to `saved_theme`; ↑/↓/j/k move; Enter applies; Esc/q/t cancel
  - contract: applying sets `saved_theme`, returns to `Normal` and yields `Action::SaveTheme(&'static str)`
  - contract: `Target::ThemeRow(usize)` applies on click, `Target::ThemeOutside` cancels, the wheel moves
  - contract: `TuiOptions.save_theme: Box<dyn Fn(&str) -> Result<(), String> + Send>`; `run` calls it for `SaveTheme`
  - contract: `pub(crate) fn theme_saved(&mut self, name: &str, result: Result<(), String>)` — flashes `theme: <name>` or `theme not saved: <error>`
  - tests: `theme_pick_*` for preview, cancel, apply, clamping, mouse, and an interrupting `open_new_workspace` dropping the preview
  - done: `cargo test -p octo-tui theme_pick`
- [ ] 4. Draw the picker and hit-test it
  - edit: `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/view.rs:137-177`, `:244-322`, `:691-720`, `:820-868`, `:1055-1098`
  - contract: `theme_area(screen: Rect) -> Rect` — bottom right above the status line, clipped to the screen; shared by `draw_theme_menu` and `hit`
  - contract: each row is the name plus `●` swatches of that preset's accent, working, waiting, ok and error on its `base`
  - contract: status line shows `↑/↓ choose  enter save  esc cancel`; the prefix menu lists `t theme` under "View & session"
  - tests: `theme_menu_*` for the names drawn, sidebar colors following the selection, hits on rows and outside, and a tiny screen not panicking
  - done: `cargo test -p octo-tui theme_menu`

--- session cut: octo-tui -> octo ---

- [ ] 5. Connect the picker to the config file
  - edit: `crates/octo/src/main.rs` | read: `crates/octo/src/main.rs:205-235`, `:427-453`
  - contract: `save_theme` calls `config::save_theme(&paths::config_path(), name)` and formats errors with `{e:#}`
  - done: `cargo clippy -p octo --all-targets -- -D warnings`
- [ ] 6. Try it by hand with a throwaway config
  - run: `XDG_CONFIG_HOME=$(mktemp -d) cargo run -p octo -- --session theme-test`, then preview, cancel, save, detach and attach again with the same directory
  - done: the saved theme is back on re-attach; then `cargo run -p octo -- --session theme-test kill-server`

## Fresh session
- [ ] 7. Write `docs/decisions/0020-theme-picker.md` from `git diff` + `PLAN.md`, and update the docs
  - edit: `docs/decisions/0020-theme-picker.md` (new), `docs/agents.md`, `docs/architecture.md` | read: `docs/agents.md:217-263`, `docs/architecture.md:1-41`
  - contract: the ADR records that octo now writes `config.toml`, only for `theme` and only when the user applies one
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
