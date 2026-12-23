# Tasks: sidebar resize
Status: not started

- [ ] 1. Make the sidebar width a value on `App` that `layout` receives
  - edit: `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/lib.rs` | read: `view.rs:47-53`, `view.rs:83-109`, `view.rs:4442-4457`, `app.rs:825`, `app.rs:940`, `lib.rs:260-265`
  - contract: `pub fn layout(area: Rect, sidebar: Option<u16>, show_bar: bool) -> Areas`; full sidebar iff `Some` and `main.width >= 70`, drawn `min(width, main.width - 40)`
  - contract: `App.sidebar_width: u16` (init 30); `App::sidebar_cols(&self) -> Option<u16>` is `Some(sidebar_width)` iff `wide_sidebar`; callers pass it, tests pass `Some(SIDEBAR_WIDTH)`/`None`
  - contract: in `app.rs`, `pub const SIDEBAR_WIDTH: u16 = 30`, `SIDEBAR_MIN: u16 = 20`, `SIDEBAR_MAX: u16 = 80`, re-exported from `lib.rs`; `view.rs` uses them
  - callers: `lib.rs:261`; `view.rs` 311, 630, 806, 912, 3333, 3351, 3462; tests 4443, 4721, 5259, 5318, 6136, 7141, 7150, 7330, 7379, 7872
  - test: `layout_uses_the_sidebar_width` (45 at 120 columns; 80 at 90 columns draws 50; any at 69 is the rail)
  - done: `cargo test -p octo-tui layout_`

- [ ] 2. Hit-test the edge and drag it
  - edit: `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/app.rs` | read: `view.rs:311-355`, `view.rs:5313-5342`, `app.rs:605-622`, `app.rs:871-875`, `app.rs:3437-3509`
  - contract: `Target::SidebarEdge { max: u16 }`: last column of `areas.sidebar` or `areas.rail`, tested before their rows; `max = min(80, columns - 40)`; no target under 70 columns
  - contract: `pub struct SidebarResize { pub max: u16, pub start: u16 }`, `App.sidebar_resize: Option<SidebarResize>`; starts on a left press in `Normal | Scroll | Diff`
  - contract: Drag: `w = column + 1`; `w < 14` → `wide_sidebar = false`; else `wide_sidebar = true`, `sidebar_width = w.clamp(20, max)`
  - contract: Up ends it: on the rail, `sidebar_width = start` and no action; else `Action::SaveSidebarWidth(u16)` iff width != `start`. A new Down means the release was lost: end the same way without saving, then handle the press
  - contract: `run`'s action match needs an arm: call `opts.save_sidebar_width`, then `app.sidebar_width_saved(result)`; add the option (task 4 signature) here, and a no-op closure in `main.rs` until task 4
  - tests: `sidebar_edge_drag_resizes_and_saves`, `sidebar_edge_snaps_to_the_rail_and_back`, `sidebar_edge_press_alone_saves_nothing`, `sidebar_edge_is_inert_when_narrow`
  - done: `cargo test -p octo-tui sidebar_edge`

- [ ] 3. Reset on double-click; accent the edge while dragged (after: 2)
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` | read: `view.rs:1060-1083`, `view.rs:1164-1170`
  - contract: `fn press_sidebar_edge(&mut self, max: u16, now: Instant) -> Vec<Action>`; second press within 400 ms → width 30, `wide_sidebar = true`, save iff changed, no drag started; a Drag clears the first press
  - contract: `border_style` in `draw_sidebar` and `draw_rail` is `theme.accent` while `sidebar_resize` is `Some`
  - tests: `sidebar_edge_double_click_resets`, `sidebar_edge_slow_clicks_do_not_reset`, `sidebar_edge_is_accented_while_dragged`
  - done: `cargo test -p octo-tui sidebar_edge`

--- session cut: octo-tui -> octo ---

- [ ] 4. Read and write `sidebar_width`
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `crates/octo-tui/src/lib.rs` | read: `config.rs:1`, `config.rs:260-299`, `config.rs:326-336`, `config.rs:701-725`, `config.rs:850-930`, `main.rs:658-675`, `lib.rs:92-121`, `lib.rs:242-244`, `lib.rs:362-365`
  - contract: `TuiOptions.sidebar_width: u16`, `TuiOptions.save_sidebar_width: Box<dyn Fn(u16) -> Result<(), String> + Send>`; `run` sets `app.sidebar_width`
  - contract: `Config.sidebar_width: u16`; outside 20–80 → `invalid sidebar_width <n>: expected 20 to 80`
  - contract: `pub fn save_sidebar_width(path: &Path, width: u16) -> Result<()>`; `write_theme`/`with_theme` become `write_key`/`with_key(text, key: &str, value: toml_edit::Value)`, shared by both; fix the module doc on line 1
  - tests: `parses_sidebar_width`, `rejects_bad_sidebar_width`, `save_sidebar_width_keeps_the_rest` (theme, comments and a `[web]` table survive; key lands above the tables)
  - done: `cargo test -p octo config::`

- [ ] 5. Check rows at 20 and 80 columns, fix what overlaps (after: 1)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1587-1760`, `view.rs:5345-5371`, `view.rs:7554-7600`
  - contract: at 20 columns, in both orders, the state glyph and the start of the name always show; badges, todos and gauge drop out rather than overlap
  - tests: `sidebar_rows_fit_the_narrowest_width`, `sidebar_rows_use_the_widest_width`
  - done: `cargo test -p octo-tui sidebar_`

## Fresh session
- [ ] 6. Document it and write `docs/decisions/0092-sidebar-resize.md` from `git diff` + `PLAN.md`
  - edit: `docs/decisions/0092-sidebar-resize.md` (new), `docs/decisions/0020-theme-picker.md` (amended-by note), `docs/architecture.md:247-251`
  - done: records shipped behavior and deviations from `PLAN.md`
- [ ] 7. Update user-facing text, then run Verify and try it by hand
  - edit: `README.md` (features near 82, config block near 326), `crates/octo-tui/src/help.rs:99` (`("drag sidebar edge", "resize it")`)
  - by hand: `cargo run -p octo -- --session resize-test`: drag, snap to the rail, double-click, reattach; then `kill-server`. This writes the real `config.toml`, so set `XDG_CONFIG_HOME` to a temporary directory
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
