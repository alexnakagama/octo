# Tasks: workspace switcher with previews
Status: not started

All paths are under `crates/octo-tui/src/` unless they start with `docs/` or `README`.

- [ ] 1. Add a grid whose cards have a maximum size
  - edit: `cards.rs` | read: `cards.rs:1-70`, `cards.rs:187-235`
  - contract: `Grid::capped(area: Rect, n: usize, max_w: u16, max_h: u16) -> Option<Grid>` — `Grid::new`, then `area` shrunk to `cols*max_w` × `rows*max_h` and centred
  - done: `cargo test -p octo-tui cards::` (new test `capped_grid_is_centred`)
- [ ] 2. Expose what a card shows of any workspace
  - edit: `app.rs` | read: `app.rs:766-776`, `app.rs:1118-1160`, `app.rs:1225-1235`
  - contract: `App::workspace_splits(&self, id: WorkspaceId) -> Option<Splits>` — `None` when empty; `load_view` shares its fallback
  - contract: `App::workspace_hidden(&self, id: WorkspaceId) -> Vec<PaneId>` — panes in no tile, in sidebar order
  - contract: `App::workspace_changes(&self, id: WorkspaceId) -> (u32, u32)` — summed insertions, deletions
  - done: `cargo test -p octo-tui workspace_cards_data` (current, visited, never opened, empty)
- [ ] 3. Add the mode, its keys and its upkeep
  - edit: `app.rs`, `view.rs` (mode match at `view.rs:898-912`), `status.rs` (`status.rs:84-96`, `status.rs:412-440`)
  - read: `app.rs:183-192`, `app.rs:1688-1720`, `app.rs:2674-2692`, `app.rs:2793-2826`, `app.rs:3143-3147`, `app.rs:4470-4480`, `app.rs:4586-4592`
  - contract: `Mode::WorkspaceCards { selected: WorkspaceId }`; `pub workspace_cols: usize`, default 0
  - contract: `App::set_workspace_cols(&mut self, cols: usize)` — 0 while cards are open turns them into the list
  - contract: `Tab` swaps with `Mode::Navigator`; a removed selected workspace selects `current`; fewer than 2 left turns to the list
  - contract: badge `WORKSPACES`; hints for move, open, `1-9`, `tab` list, `esc`; the list's hints gain `tab` cards when available
  - done: `cargo test -p octo-tui workspace_cards_keys && cargo test -p octo-tui navigator`

--- session cut: state -> drawing ---

- [ ] 4. Lay the cards out and tell the app how many columns fit
  - edit: `view.rs`, `lib.rs` | read: `view.rs:3405-3420`, `view.rs:3536-3543`, `lib.rs:264-277`
  - contract: `workspace_grid(app: &App, screen: Rect) -> Option<Grid>` — over `board_area`; `None` under 2 workspaces
  - contract: `pub fn workspace_cols(app: &App, screen: Rect) -> usize`, passed to `set_workspace_cols` in the event loop
  - done: `cargo test -p octo-tui workspace_cards_layout`
- [ ] 5. Draw the cards (after: 2, 4)
  - edit: `view.rs` | read: `view.rs:411-430`, `view.rs:716-726`, `view.rs:2072-2080`, `view.rs:3423-3446`, `split.rs:62-83`, `split.rs:265-269`
  - contract: `draw_workspace_cards(f: &mut Frame, app: &App, selected: WorkspaceId)` — `Clear`, then a card per grid rect
  - contract: `draw_minimap(f: &mut Frame, app: &App, id: WorkspaceId, area: Rect)` — tiles from `Splits::areas`; bordered from 3×3, else glyph only; empty workspace says `no agents yet`
  - done: `cargo test -p octo-tui workspace_cards_draw` (split layout, `+` row, footer, empty, 36×7 card)
- [ ] 6. Mouse: click opens, wheel moves (after: 4)
  - edit: `view.rs`, `app.rs` | read: `view.rs:195-200`, `view.rs:241-256`, `app.rs:3706-3713`, `app.rs:3929-3935`
  - contract: `Target::WorkspaceCard(WorkspaceId)` from `hit` through `workspace_grid`; a click outside any card closes
  - done: `cargo test -p octo-tui workspace_cards_mouse`

--- session cut: code -> docs ---

## Fresh session
- [ ] 7. Update the user docs
  - edit: `docs/agents.md` (`docs/agents.md:628-629`), `README.md` (features list, key table at `README.md:202-212`)
  - done: `grep -n "Tab" docs/agents.md` shows the swap
- [ ] 8. Write `docs/decisions/0097-workspace-cards.md` from `git diff` + `PLAN.md`
  - done: records shipped behavior and deviations; then `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
