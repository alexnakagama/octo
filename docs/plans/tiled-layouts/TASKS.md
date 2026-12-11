# Tasks: tiled layouts
Status: not started

- [ ] 1. Per-pane resize message
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs`, `crates/octo-protocol/src/frame.rs` | read: `messages.rs:20-30,156-195`
  - contract: `pub struct PaneSize { pub pane: PaneId, pub size: Size }`; `ClientMsg::Resize { default: Size, panes: Vec<PaneSize> }`; `PROTOCOL_VERSION = 6`. Add the new variant to the `round_trips_messages` cases.
  - done: `cargo test -p octo-protocol round_trips_messages`

- [ ] 2. Engine resizes panes one by one
  - edit: `crates/octo-core/src/engine.rs` | read: `engine.rs:295-305,400-422,893-925`
  - contract: `pub fn resize(&self, default: Size, panes: &[PaneSize])`. Store the clamped `default` in `inner.size`. For each listed pane that exists and whose size changed: `resize_pty`, `emulator.resize`, `seq += 1`, emit `Snapshot` under the pane lock (ADR 0002). Skip unknown ids. Unlisted panes keep their size.
  - done: `cargo test -p octo-core resize` (update `resize_emits_snapshot_with_new_size`; add `resize_leaves_unlisted_panes_alone`)

- [ ] 3. Server passes the new message through
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` | read: `connection.rs:115-125`, `attach.rs:160-180`
  - contract: `ClientMsg::Resize { default, panes } => engine.resize(default, &panes)`
  - done: `cargo test -p octo-server --test attach`

--- session cut: core/server -> tui ---

- [ ] 4. Grid layout (pure)
  - edit: `crates/octo-tui/src/grid.rs` (new), `crates/octo-tui/src/lib.rs` (`mod grid`)
  - contract: `pub const MIN_TILE: (u16, u16) = (20, 4)`; `pub fn fit(area: Rect, wanted: usize) -> usize` (most tiles ≤ wanted that meet MIN_TILE, at least 1); `pub fn tiles(area: Rect, n: usize) -> Vec<Rect>` (⌈√n⌉ cols, rows filled left to right, the last row stretched; the remainder goes to the last col/row; no gaps)
  - done: `cargo test -p octo-tui grid`

- [ ] 5. App state: zoom, cap, visible set, per-pane sizes
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:152-200,209-260,431-452,607-669`
  - contract: fields `zoomed: bool`, `max_tiles: usize`, `sent_sizes: HashMap<PaneId, Size>`, `sent_default: Option<Size>`; `App::new(welcome, cwd, prefix, layout: LayoutOpts)`; `pub fn visible(&self, fits: usize) -> Vec<PaneId>` (zoomed → [focused]; else a window of `min(max_tiles, fits)` consecutive panes containing focused); `pub fn set_sizes(&mut self, default: Size, sizes: Vec<PaneSize>) -> Option<Action>` (sends only the changed entries; None if nothing changed). Prefix `z` toggles `zoomed`. Replaces `set_pane_size`/`pane_size`.
  - done: `cargo test -p octo-tui app::` (update `resize_only_when_changed`; add `zoom_toggles_visible_set`, `visible_window_follows_focus`)

- [ ] 6. View draws tiles
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:18-80,145-196,416-520`
  - contract: `Areas { sidebar, main: Rect, status }`, plus `pub fn tile_areas(app: &App, main: Rect) -> Vec<(PaneId, Rect /*header*/, Rect /*term*/)>` using `grid::fit` + `app.visible` + `grid::tiles`. `draw_pane` takes one tile; the focused header gets a highlight style, and the cursor, scroll and diff only apply in the focused tile. The empty-state message is drawn across `main`. Add a `z zoom` entry to the prefix hints.
  - done: `cargo test -p octo-tui view::` (add `draws_two_tiles_side_by_side`, `zoomed_draws_only_focused`)

- [ ] 7. Run loop sends tile sizes; config options
  - edit: `crates/octo-tui/src/lib.rs`, `crates/octo/src/config.rs`, `crates/octo/src/main.rs` | read: `lib.rs:37-44,100-115`, `config.rs:14-31,72-100,130-180`, `main.rs:200-212`
  - contract: `TuiOptions.layout: LayoutOpts { zoomed: bool, max_tiles: usize }` (in octo-tui, re-exported). Each loop: compute `tile_areas`, call `app.set_sizes(main_term_size, tiles → PaneSize)`. Config: `layout = "tiled"|"zoomed"` (default tiled), `max_tiles` 1..=9 (default 4); reject other values.
  - done: `cargo test -p octo config` (extend `every_setting_is_read`, `unknown_keys_and_values_are_rejected`)

## Fresh session
- [ ] 8. Manual check by hand: `cargo run -p octo -- --session tiles`, spawn 3 shells, toggle `z`, toggle the sidebar, shrink the terminal, run `stty size` in each tile. Then `octo --session tiles kill-server`.
  - done: every tile's `stty size` matches its drawn area
- [ ] 9. Write `docs/decisions/0011-tiled-layouts.md` from `git diff` + `PLAN.md`; update `docs/architecture.md` (Resize data flow, "Known limits") and the config docs with `layout`/`max_tiles`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
