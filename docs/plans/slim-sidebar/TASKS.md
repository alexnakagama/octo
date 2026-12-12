# Tasks: Slim sidebar
Status: not started

- [ ] 1. Make `layout` return the rail
  - edit: `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/lib.rs` | read: `view.rs:28-90`, `view.rs:2572-2581`, `app.rs:505-510`, `lib.rs:134-141`
  - contract: `App::show_sidebar` → `App::wide_sidebar: bool` (rename every use); `layout(area: Rect, wide_sidebar: bool, show_bar: bool) -> Areas`; new `Areas::rail: Option<Rect>`; `RAIL_WIDTH: u16 = 5`, `MIN_WIDTH_FOR_RAIL: u16 = RAIL_WIDTH + 40`
  - contract: never both `sidebar` and `rail`; width 50 → rail, 44 → neither
  - test: replace `layout_hides_sidebar_when_narrow` with `layout_slims_sidebar_when_narrow` (120 wide, 120 slim, 50, 44)
  - done: `cargo test -p octo-tui layout_slims`
- [ ] 2. Compute the rail's rows
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:830-930`, `app.rs:626-667`
  - contract: `enum RailRow { Total(usize), Heading(SidebarGroup, usize), Summary(SidebarGroup, usize), Pane(PaneId) }`
  - contract: `rail_rows(app: &App, inner: Rect) -> Vec<(RailRow, Rect)>`, every row 1 high; no agents → empty
  - contract: grouped: gap 1, then gap 0, then `Summary` only; flat: `Total` + panes, then `Summary` only (count by `PaneEntry::group`); never past `inner`
  - test: `rail_rows_*` for both orders and each fallback
  - done: `cargo test -p octo-tui rail_rows`
- [ ] 3. Draw the rail
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:299-308`, `view.rs:418-425`, `view.rs:739-817`, `view.rs:935-948`
  - contract: `draw_rail(f: &mut Frame, app: &App, area: Rect)`, called from `draw` when `areas.rail` is set; styled as `draw_sidebar`, no title text
  - contract: pane row = first mark of `sidebar_marks` + live `state_glyph`; focused row has the `selection` background
  - contract: `Summary` glyphs: Waiting, Working and Idle from `state_glyph`; colors from `sidebar_heading`
  - test: `rail_draws_*`: grouped, flat, focused mark, summary when short
  - done: `cargo test -p octo-tui rail_draws`
- [ ] 4. Make the rail clickable and cover the toggle
  - edit: `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/app.rs` | read: `view.rs:254-275`, `view.rs:4034-4062`, `view.rs:3846-3855`, `app.rs:2865`
  - contract: `hit` → `Target::Sidebar(id)` on `RailRow::Pane`, `None` on other rail rows
  - test: `rail_hit_finds_agents`; `rail_renames_in_a_dialog`; `rail_toggles_with_prefix_s` (press twice → full again)
  - done: `cargo test -p octo-tui rail_`
- [ ] 5. Try it by hand, then run Verify (after: 4)
  - check: `cargo run -p octo -- --session slim`; toggle with prefix `s`, resize across 70 and 45 columns, click and right-click a glyph, toggle order with prefix `S`; then `cargo run -p octo -- --session slim kill-server`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`

## Fresh session
- [ ] 6. Write `docs/decisions/0033-slim-sidebar.md` from `git diff` + `PLAN.md`, and update the docs
  - edit: `docs/decisions/0033-slim-sidebar.md` (new), `docs/agents.md`, `docs/architecture.md` | read: `docs/agents.md:369-384`, `docs/architecture.md:27-29`, `docs/decisions/0032-grouped-sidebar.md:1-8`
  - also: mark 0032 as amended by 0033; archive `PLAN.md` as `docs/plans/archive/slim-sidebar.md` with a `Status: done <date>` line and delete this folder
  - done: records shipped behavior and deviations from `PLAN.md`
