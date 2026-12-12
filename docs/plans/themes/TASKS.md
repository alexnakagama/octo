# Tasks: themes
Status: not started

Line numbers are from commit 09fa3ba; they shift after task 2, so find by symbol from then on.

- [ ] 1. Add `Theme` with the default preset, store it in `App`, and pin today's colors in a test
  - edit: `crates/octo-tui/src/theme.rs` (new), `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/lib.rs` | read: `app.rs:239-342`, `lib.rs:1-50`, `view.rs:1211-1270`
  - contract: `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct Theme` with `pub Color` fields: `base` Reset, `text` Reset, `muted` DarkGray, `tab` Gray, `border` DarkGray, `accent` Cyan, `on_accent` Black, `status_bg` 234, `surface` 235, `selection` 236, `surface_focused` 240, `starting` Blue, `working` Yellow, `waiting` Magenta, `idle` DarkGray, `ok` Green, `error` Red, `warn` Yellow
  - contract: `impl Default for Theme`; `pub theme: Theme` on `App`, defaulted in `App::new` (signature unchanged); `pub use theme::Theme`
  - contract: new `view.rs` test `default_theme_colors` asserts cell fg/bg of focused header, sidebar row, status bar; passes before task 2
  - done: `cargo test -p octo-tui default_theme_colors`
- [ ] 2. Use theme roles in the bar, sidebar, pane header, dividers and diff
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:222-611`
  - contract: `state_glyph(state: AgentState, frame: usize, theme: &Theme) -> (&'static str, Color)`; `draw_diff(f, diff, theme, area)`; `dark_gray()` becomes `fg(theme.muted)`; sidebar and headers set fg `text`
  - done: `cargo test -p octo-tui view::`
- [ ] 3. Use theme roles in the status line and every overlay
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:310-324`, `view.rs:644-1144`
  - contract: `fn overlay_block(theme: &Theme) -> Block<'static>` (bordered, accent border, `text` on `base`) shared by all 6 overlays; `key_column`, `navigator_*` take or reach the theme
  - contract: no `Color::`, `.dark_gray()`, `.cyan()` or `.yellow()` left in `view.rs` outside `mod tests`
  - done: `cargo test -p octo-tui view::`
- [ ] 4. Add the four presets and `Theme::parse`
  - edit: `crates/octo-tui/src/theme.rs`
  - contract: `Theme::parse(name: &str) -> Result<Theme, String>` — error names the input and every valid preset
  - contract: tests: each preset parses, unknown name errors, non-default presets have no `Reset` and `text != base`
  - done: `cargo test -p octo-tui theme::`

--- session cut: octo-tui -> octo ---

- [ ] 5. Read `theme` from the config and pass it to the TUI
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `crates/octo-tui/src/lib.rs` | read: `config.rs:12-55`, `config.rs:104-151`, `config.rs:211-224`, `main.rs:438-445`, `lib.rs:38-49`, `lib.rs:113-114`
  - contract: `RawConfig.theme: Option<String>`, `Config.theme: Theme`, `TuiOptions.theme: Theme`; `run` sets `app.theme` beside `sidebar_order`; tests for valid, missing and unknown names
  - done: `cargo test -p octo config`

--- session cut: theme -> layout polish ---

- [ ] 6. Declutter sidebar entries
  - edit: `crates/octo-tui/src/view.rs` | read: `sidebar_entry`, `draw_sidebar`, test `sidebar_shows_change_stats_only_when_they_fit`
  - contract: word only for Waiting/Exited; `+N` in `ok`, `−N` in `error`; focused entry gets an accent `▌` on every line, split-visible keeps `▎`; title row right-aligns "N agents" when it fits
  - done: `cargo test -p octo-tui sidebar`
- [ ] 7. Space sidebar entries when they all fit
  - edit: `crates/octo-tui/src/view.rs` | read: `sidebar_rows`, the `hit_sidebar_rows_*` and `hit_finds_sidebar_headers_and_terminals` tests
  - contract: `sidebar_rows` adds a 1-row gap iff `sum(heights) + n - 1 <= inner.height`; clicking a gap hits no pane; add a test that a full list has no gaps
  - done: `cargo test -p octo-tui hit_`
- [ ] 8. Round the overlay borders
  - edit: `crates/octo-tui/src/view.rs` | read: `overlay_block`, `hit`
  - contract: `BorderType::Rounded` in `overlay_block`; inner areas unchanged
  - done: `cargo test -p octo-tui view::`

## Fresh session
- [ ] 9. Document the setting and write `docs/decisions/0019-themes.md` from `git diff` + `PLAN.md`
  - edit: `docs/agents.md`, `docs/decisions/0019-themes.md` (new) | read: `docs/agents.md:216-258`
  - done: `agents.md` lists the presets and the truecolor note; the ADR records shipped behavior and deviations
