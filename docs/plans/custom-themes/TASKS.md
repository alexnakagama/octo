# Tasks: Custom themes
Status: not started

- [ ] 1. Add named themes and setting a color by key
  - edit: `crates/octo-tui/src/theme.rs`, `crates/octo-tui/src/lib.rs` (export `NamedTheme`) | read: `theme.rs:1-60,112-183`, `lib.rs:39-46`
  - contract: `pub struct NamedTheme { pub name: String, pub theme: Theme }` (Debug, Clone, PartialEq, Eq)
  - contract: `Theme::set(&mut self, key: &str, color: Color) -> Result<(), String>` — unknown key lists the valid ones
  - contract: `Theme::set_syntax(&mut self, key: &str, color: Color) -> Result<(), String>` — from `None`, the others become `text`
  - done: `cargo test -p octo-tui theme::`
- [ ] 2. Parse `[themes.<name>]` (after: 1)
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs` (pass `config.theme.theme`) | read: `config.rs:147-183,269-274,369-372,501-539,768-780,944-957`, `main.rs:658-680`
  - contract: `RawTheme { extends: Option<String>, syntax: BTreeMap<String, String>, #[serde(flatten)] colors: BTreeMap<String, String> }`
  - contract: `Config.theme: NamedTheme`, `Config.themes: Vec<NamedTheme>` (custom only, by name); `theme` may name either kind, and the unknown-theme error lists both
  - contract: `save_theme` drops its `Theme::parse` check; `try_write_key` already parses the result before writing
  - tests: extends, defaults, syntax, each error, saving a custom name keeps its table
  - done: `cargo test -p octo config::`

--- session cut: config -> tui ---

- [ ] 3. Track the theme by name and list custom themes in `App` (after: 2)
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/lib.rs`, `crates/octo/src/main.rs` | read: `app.rs:140-150,917-920,1016-1026,2692-2724,5166-5180,9594-9705`, `lib.rs:92-132,246-256,362-377`, `main.rs:658-680`
  - contract: `App.saved_theme_name: String` beside `saved_theme`; `App.custom_themes: Vec<NamedTheme>`
  - contract: `App::themes(&self) -> impl Iterator<Item = (&str, Theme)>` — presets, then custom; `ThemePick.selected` and `ThemeRow` index it
  - contract: `Action::SaveTheme(String)`; `TuiOptions.theme: NamedTheme`, `TuiOptions.themes: Vec<NamedTheme>`
  - done: `cargo test -p octo-tui theme_ && cargo check -p octo`
- [ ] 4. Reload custom themes when the picker opens (after: 3)
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/lib.rs`, `crates/octo/src/main.rs` | read: `app.rs:2692-2724,4585-4600`, `lib.rs:92-132,362-377`, `main.rs:670-678`
  - contract: `Action::LoadThemes`, returned by `open_theme_pick`; `TuiOptions.load_themes: Box<dyn Fn() -> Result<Vec<NamedTheme>, String> + Send>`
  - contract: `App::themes_loaded(&mut self, Result<Vec<NamedTheme>, String>)` — Ok replaces the list, recolors the saved theme and reselects it by name; Err keeps all and flashes
  - done: `cargo test -p octo-tui theme_ && cargo check -p octo`
- [ ] 5. Draw the marker and the custom group (after: 3)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:264-278,3022-3097,4244-4256,4303-4311,6953-7034`
  - contract: one helper maps screen rows to the heading or a theme index, for draw, scroll and `hit`; no custom themes → no heading
  - contract: `theme_area` takes the app; names are measured with `width` and cut to 24 columns with `truncate`
  - contract: `✓` before the saved name; `help_footer` shows `saved_theme_name`
  - tests: click below the heading picks the right theme, click on it does nothing, tiny screen, marker stays while previewing
  - done: `cargo test -p octo-tui theme_menu`

## Fresh session
- [ ] 6. Document it
  - edit: `docs/decisions/0099-custom-themes.md` (new), `README.md`, `docs/agents.md` | read: `README.md:328-360`, `docs/agents.md:586-600,654-663,700-707`
  - contract: ADR from `git diff` + `PLAN.md`; mark 0019 and 0020 as amended; docs list every key with an example
  - done: `grep -n 'themes\.' README.md docs/agents.md`
- [ ] 7. Verify and try it by hand
  - contract: with `--session themes-test`: edit a color, reopen the picker, see it; break the file, see the toast; then `kill-server`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
