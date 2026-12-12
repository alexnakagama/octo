# Tasks: live agent cards in the overview
Status: not started
All source paths are under `crates/octo-tui/src/`. New helpers warn as unused until task 5; run clippy from then on.

- [ ] 1. Expose the live screen of a mirror
  - edit: `mirror.rs` | read: `mirror.rs:46-85`
  - contract: `PaneMirror::live(&self) -> Cow<'_, vt100::Screen>` — borrowed when not scrolled; `last_line` uses it
  - done: `cargo test -p octo-tui mirror::`
- [ ] 2. Let `TermView` draw chosen rows
  - edit: `widget.rs` | read: `widget.rs:12-90`
  - contract: `TermView::rows(self, rows: &'a [u16]) -> Self` — draws those screen rows top down; default unchanged; a wide char whose second half is past `area` is left blank
  - done: `cargo test -p octo-tui widget::`
- [ ] 3. Pick the rows worth showing
  - edit: `cards.rs` (new), `lib.rs` (add `mod cards;`) | read: `widget.rs:93-120`
  - contract: `cards::preview_rows(screen: &vt100::Screen, height: u16) -> Vec<u16>` — ascending, at most `height`; blank screen gives empty
  - tests: input box cut, permission prompt kept, lone rule kept, blank runs collapsed
  - done: `cargo test -p octo-tui cards::`
- [ ] 4. Lay out the grid
  - edit: `cards.rs`
  - contract: `Grid::new(area: Rect, n: usize) -> Option<Grid>` (`None` if `n == 0` or no minimum card fits); `Grid::cols(&self) -> usize`; `Grid::cards(&self, selected: usize) -> Vec<(usize, Rect)>` — visible cards only, always including `selected`
  - tests: 1, 4 and 5 cards; scrolling with many; too small; cards never overlap or leave `area`
  - done: `cargo test -p octo-tui cards::`

--- session cut: helpers -> ui ---

- [ ] 5. Draw the cards and hit-test them
  - edit: `view.rs` | read: `view.rs:149-187`, `view.rs:269-360`, `view.rs:843-915`, `view.rs:1697-1757`
  - contract: `fn overview_grid(app: &App, screen: Rect) -> Option<Grid>` (screen minus the status line), the one source for `draw_overview` and `hit`; any cell of a card, border included, gives `Target::OverviewRow(index)`, elsewhere `OverviewOutside`; `None` keeps today's list in both
  - `overview_area` stays: the navigator uses it. `Clear` the grid area first
  - tests: update `view.rs:2248-2264`, `view.rs:2335-2357`, `view.rs:3043-3057`; add: colored output in a card, waiting and selected borders, list fallback on a small screen
  - done: `cargo test -p octo-tui overview`
- [ ] 6. Move through the grid
  - edit: `app.rs`, `view.rs`, `lib.rs` | read: `app.rs:1154-1192`, `app.rs:1850-1860`, `app.rs:3278-3306`, `view.rs:1222-1231`, `lib.rs:129-162`
  - contract: `App.overview_cols: usize` (starts at 1), set each loop before `draw` from `view::overview_cols(app: &App, screen: Rect) -> usize` (1 without a grid)
  - Left/Right and `h`/`l` move by 1; Up/Down, `j`/`k` and the wheel by `overview_cols`; Up in the first row stays put; Down into a shorter last row picks the last card, and in the last row stays put
  - status line: overview shows `←↑↓→` when there is a grid; the navigator keeps `↑/↓`
  - done: `cargo test -p octo-tui overview`

## Fresh session
- [ ] 7. Write `docs/decisions/0026-overview-cards.md` from `git diff` + `PLAN.md`; link it in `docs/architecture.md` (list at the top, line 100) and update `docs/agents.md:39-43`
  - done: records shipped behavior and deviations from `PLAN.md`, and whether the input-box rule was checked on a real Claude pane
