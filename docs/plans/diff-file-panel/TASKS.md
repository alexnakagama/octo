# Tasks: diff file panel and viewed marks
Status: not started

All paths are in `crates/octo-tui/src/` unless they start with `docs/`. Each `done` filter must match the new tests named in its task.

- [ ] 1. Count and fingerprint each file in `parse`
  - edit: `review.rs` | read: `review.rs:24-48`, `review.rs:167-210`, `review.rs:550-608`
  - contract: `DiffFile` gains `added: u32, removed: u32, fingerprint: u64` (std `DefaultHasher`) — skips `@@` rows, and `index ` if the file has hunks
  - tests: `review_file_counts`, `review_file_fingerprint_*` (shifted hunk same, edited line differs, binary `index` differs)
  - done: `cargo test -p octo-tui review_file_`
- [ ] 2. Fold files in `DiffView`
  - edit: `app.rs` | read: `app.rs:313-401`, `app.rs:1200-1224`, `app.rs:2573-2588`, `app.rs:2841-2875`, `app.rs:5803-5837`
  - contract: `DiffView` gains `viewed: Vec<bool>` (per file), `visible: Vec<usize>` (absolute rows); `offset` indexes `visible`
  - contract: `fn set_viewed(&mut self, viewed: Vec<bool>, page: usize)` — rebuilds `visible`; a hidden cursor goes to its file's `first_row`
  - contract: `fn move_by(&mut self, delta: isize, page: usize)` steps over visible rows (j/k, PgUp/PgDn); `G` = last visible row
  - contract: `move_to` and `scroll_to` clamp `offset` by `visible.len()`; an empty diff must not panic
  - contract: `Space` on a folded header does nothing
  - tests: `diff_fold_*`, with a folded file above the cursor, for keys, wheel and range
  - done: `cargo test -p octo-tui diff_`
- [ ] 3. Mark files with `v` and keep the marks
  - edit: `app.rs` | read: `app.rs:526-536`, `app.rs:1200-1224`, `app.rs:1417-1419`, `app.rs:2238-2249`, `app.rs:2821-2875`, `app.rs:5931-5976`
  - contract: `App.viewed: HashMap<PaneId, HashMap<String, u64>>` (path → fingerprint); removed with the pane, next to `drafts`
  - contract: `open_diff` drops marks whose file is gone or whose fingerprint differs, then calls `set_viewed` before restoring the cursor
  - contract: `v` drops any range; outside a file it flashes `there is no file here`
  - tests: `diff_viewed_*` (advances, unmarks, survives close and reopen, clears on changed refetch, kept when another file changes)
  - done: `cargo test -p octo-tui diff_viewed_`

--- session cut: app state -> drawing ---

- [ ] 4. Draw folded files and the status text (after: 3)
  - edit: `view.rs`, `status.rs` | read: `view.rs:1460-1510`, `view.rs:3429-3516`, `status.rs:60-76`, `status.rs:323-371`
  - contract: `draw_diff` walks `visible` from `offset`; the selection highlight compares absolute rows
  - contract: fold row `▸ ✓ path  +I −D`, muted, counts in `ok`/`error`; its gutter shows `●` if any comment is in the file
  - contract: badge ` DIFF · 2/5 viewed · 1 comment `, the viewed part only when above 0; hints add `[ ] file` and `v viewed`
  - tests: `draws_folded_diff_*`
  - done: `cargo test -p octo-tui draws_`
- [ ] 5. Draw the file panel and toggle it with `f` (after: 4)
  - edit: `view.rs`, `app.rs` | read: `view.rs:358-420`, `view.rs:1428-1432`, `view.rs:2372-2377`, `app.rs:526-536`, `app.rs:2821-2840`
  - contract: `App.diff_files: bool` (default true), toggled by `f` in diff mode
  - contract: `fn diff_areas(app: &App, diff: &DiffView, term: Rect) -> (Option<Rect>, Rect)` — panel 20–36 columns plus a divider; `None` below 90 columns or 2 files
  - contract: `enum FileRow { Dir(String), File(usize) }`; `fn file_rows(diff: &DiffView, panel: Rect) -> Vec<(FileRow, Rect)>` — scrolled to keep the cursor's file visible
  - contract: row = `✓` if viewed, name (`truncate_start`), `●n` comments, `+I −D`; cursor's file on `selection`, viewed files muted; text through `printable`
  - tests: `diff_panel_*` (groups by directory, scrolls, hidden when narrow or one file, `f` toggles)
  - done: `cargo test -p octo-tui diff_panel_`
- [ ] 6. Click a file to jump to it (after: 5)
  - edit: `view.rs`, `app.rs` | read: `view.rs:146-185`, `view.rs:294-308`, `app.rs:2357-2425`, `app.rs:2573-2588`
  - contract: `Target::DiffFile(usize)` from `hit`, via `diff_areas` and `file_rows`; directories and the divider stay `Target::Diff`
  - contract: left press drops any range, then `move_to(first_row)`; the wheel over the panel still scrolls the diff
  - tests: `diff_panel_hit_*`, `diff_panel_click_*`
  - done: `cargo test -p octo-tui diff_panel_`

## Fresh session
- [ ] 7. Write `docs/decisions/0037-diff-file-panel.md` from `git diff` + `PLAN.md`, update the docs, run Verify
  - edit: `docs/decisions/0037-diff-file-panel.md` (new), `docs/agents.md`, `docs/architecture.md` | read: `docs/agents.md:181-206`, `docs/architecture.md:27-32`, `docs/architecture.md:199-201`
  - contract: the key table gains `v` and `f`; known limits say marks are lost on detach, like comments
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`, and the ADR records deviations from `PLAN.md`
