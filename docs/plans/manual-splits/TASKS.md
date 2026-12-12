# Tasks: manual splits
Status: not started

- [ ] 1. Add the split tree as a pure module, with tests
  - edit: `crates/octo-tui/src/split.rs` (new), `crates/octo-tui/src/lib.rs` | read: `crates/octo-tui/src/grid.rs:1-70`
  - contract: `enum Dir { Right, Down }`, `enum Side { Left, Right, Up, Down }`, `struct Splits` (binary tree, ratios in percent, clamped 10–90)
  - contract: `Splits::new(PaneId)`, `leaves() -> Vec<PaneId>`, `contains(PaneId) -> bool`, `replace(old, new) -> bool`, `split(at, Dir, new) -> bool`
  - contract: `remove(self, PaneId) -> (Option<Splits>, Option<PaneId>)` — second value is the sibling leaf to focus
  - contract: `areas(Rect) -> Vec<(PaneId, Rect)>`, `dividers(Rect) -> Vec<Divider>`; `Divider { index: usize, rect: Rect, area: Rect }` — `Right` splits only, 1 column
  - contract: `neighbour(PaneId, Side) -> Option<PaneId>`, `resize(PaneId, Side, u16)`, `set_ratio(index, u16)`; `MIN_TILE` moves here
  - done: `cargo test -p octo-tui split::` (areas plus dividers cover the area without gaps or overlap)
- [ ] 2. Make `App` own the tree and route every focus change through `show`
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` | read: `app.rs:371-403`, `app.rs:448-468`, `app.rs:658-728`, `app.rs:763-775`, `view.rs:60-78`
  - contract: `App.splits: Option<Splits>`; `views: HashMap<WorkspaceId, View>` with `View { focused, zoomed, splits }`
  - contract: `fn show(&mut self, id: PaneId)` — switches workspace first; ends scroll/review as `focus_new` does
  - contract: `remove` collapses the leaf and focuses its sibling; a lone leaf falls back to the sidebar neighbour; saved views are pruned
  - contract: `tile_areas(app, main)` keeps its signature — one leaf if zoomed or any leaf is under `MIN_TILE`
  - done: `cargo test -p octo-tui` (replace the `visible_*` tests; add: new agent replaces the focused leaf, background removal prunes)
- [ ] 3. Delete the grid and retire its options
  - edit: `crates/octo-tui/src/grid.rs` (deleted), `crates/octo-tui/src/{app.rs,lib.rs,view.rs}`, `crates/octo/src/{config.rs,main.rs}` | read: `config.rs:100-120`, `config.rs:170-255`
  - contract: `LayoutOpts`, `App::visible` and `max_tiles` are gone; `layout` and `max_tiles` still parse and do nothing
  - done: `cargo test -p octo config::`

--- session cut: layout model -> interaction ---

- [ ] 4. Add the split picker
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:567-574`, `app.rs:828-847`, `app.rs:1384-1433`
  - contract: `Mode::SplitPick { dir: Dir, selected: usize, worktree: bool }`; `split_choices() -> Vec<SplitChoice>` with `SplitChoice { Pane(PaneId), New(usize) }`
  - contract: extract `spawn_request(&self, profile: usize, worktree: bool) -> Option<SpawnRequest>` from `on_key_spawn`
  - contract: `pending_split: Option<(PaneId, Dir)>` is used by `Spawned`, cleared by `Error` — target gone: plain `show`
  - done: `cargo test -p octo-tui split_pick`
- [ ] 5. Add the prefix keys (after: 4)
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:1272-1382`
  - contract: `|` `-` open the picker; `0` removes the focused split (flash if it is the only one); arrows and Shift+arrows as in PLAN
  - done: `cargo test -p octo-tui prefix_`
- [ ] 6. Draw the picker, dividers, sidebar marks and key hints (after: 4)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:186-214`, `view.rs:390-419`, `view.rs:559-640`, `view.rs:731-770`
  - contract: the picker follows `draw_spawn_menu`; the sidebar marks agents that are visible but not focused; `PREFIX` hints show split and unsplit
  - done: `cargo test -p octo-tui view::`
- [ ] 7. Drag dividers with the mouse
  - edit: `crates/octo-tui/src/{app.rs,view.rs}` | read: `app.rs:990-1048`, `view.rs:80-163`
  - contract: `Target::Divider { index: usize, area: Rect }`; `App.drag` is set on left press, updates the ratio on drag, ends on release
  - contract: an active drag is handled before `on_wheel_or_passthrough` — a program using the mouse must not receive it
  - done: `cargo test -p octo-tui divider`
- [ ] 8. Run Verify from `CLAUDE.md`, then try it by hand
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`; by hand with `--session splits`: split, swap, resize, zoom, close, shrink the terminal

## Fresh session
- [ ] 9. Write `docs/decisions/0018-manual-splits.md` from `git diff` + `PLAN.md`, and update the docs
  - edit: ADR 0018 (new), ADR 0011 (status), `docs/architecture.md:141-143` and its ADR list, `docs/agents.md:219-220`
  - done: records shipped behavior and deviations from `PLAN.md`
