# Tasks: phone screen view (colors + diff)
Status: not started

- [ ] 1. Add styled capture to the emulator
  - edit: `crates/octo-core/src/term.rs` | read: `crates/octo-core/src/term.rs:144-200` (`text`, `history_formatted`)
  - contract: `pub enum Color { Default, Idx(u8), Rgb(u8,u8,u8) }`; `pub struct Run { pub text: String, pub fg: Color, pub bg: Color, pub bold: bool, pub italic: bool, pub underline: bool, pub inverse: bool }`; `pub type StyledLine = Vec<Run>`; `Emulator::styled(&self, max: usize) -> Vec<StyledLine>` returns the last `max` rows of history + screen, oldest first. Equal-attr cells are merged, wide continuations skipped, trailing blank rows trimmed.
  - done: `cargo test -p octo-core term::tests::styled`
- [ ] 2. Expose it through Pane and Engine (after: 1)
  - edit: `crates/octo-core/src/pane.rs`, `engine.rs`, `lib.rs` | read: `crates/octo-core/src/pane.rs:100-113`, `engine.rs:344-356`
  - contract: `Pane::styled(&self, max: usize) -> Vec<StyledLine>`; `Engine::styled_tail(&self, pane: PaneId, max: usize) -> Option<Vec<StyledLine>>`, taken under the pane lock like `capture`. Re-export `term::{Color, Run, StyledLine}` is already reachable via `pub mod term`, so check, don't duplicate.
  - done: `cargo test -p octo-core styled`

--- session cut: octo-core -> octo-server ---

- [ ] 3. Tail route returns styled JSON
  - edit: `crates/octo-server/src/web.rs` | read: `web.rs:660-672` (`tail_text`), `web.rs:786-800` (`answer` arms), `web.rs:1432-1450` (`tail_reaches_into_history`)
  - contract: replace `tail_text` with `fn tail_json(engine: &Engine, pane: PaneId, lines: usize) -> Option<Value>` → `{"lines":[[{"t","fg"?,"bg"?,"b"?,"i"?,"u"?,"r"?}]]}`; `Color::Idx(n)`→`n`, `Rgb`→`"#rrggbb"`, `Default`→key omitted. Response `application/json`. Update `tail_reaches_into_history`; add a test that a red bold run comes through as `fg:1,b:1`.
  - done: `cargo test -p octo-server web::tests::tail`
- [ ] 4. Add the diff route and `changes` in status
  - edit: `crates/octo-server/src/web.rs` | read: `web.rs:470-480` (`Route`), `web.rs:598-607` (`pane_route`), `web.rs:636-660` (`pane_json`), `crates/octo-server/src/connection.rs:191-200`
  - contract: `Route::Diff(PaneId)` for `"diff"`; `const WEB_DIFF_BYTES: usize = 256 * 1024`; `fn diff_json(engine, pane) -> Vec<u8>`: 200 `{"text","truncated"}` (truncated also when the web cap cuts), 404 unknown pane, 422 `text/plain` reason on `CoreError`. Read-only devices allowed. `pane_json` gains `"changes": {"added","removed","files"}` or null (field names from `DiffStat`, messages.rs:111). Extend `parses_the_three_routes`; add a rig test for a pane without a worktree → 422, and one with a worktree → 200.
  - done: `cargo test -p octo-server web::tests`

--- session cut: server -> page ---

- [ ] 5. Render colored runs on the page
  - edit: `crates/octo-server/src/web/index.html` | read: `index.html:9-124` (CSS), `index.html:269-279` (`loadTail`)
  - contract: `loadTail` parses JSON and builds one `div` per line with `span`s per run. Text is only ever set via `textContent`. fg/bg 0–15 → CSS vars `--c0…--c15`, 16–255 → computed `rgb()`, `"#rrggbb"` checked with `/^#[0-9a-f]{6}$/` before use. `r` swaps fg/bg; `b/i/u` → classes. Keep the scroll-to-bottom `jump` behavior.
  - done: `cargo test -p octo-server web::tests::page_never_parses_text_as_markup`, plus render in headless Firefox with a stubbed tail
- [ ] 6. Add the diff view to the page (after: 4, 5)
  - edit: `crates/octo-server/src/web/index.html` | read: `index.html:171-196` (`newRow`), `index.html:281-298` (`fillRow`)
  - contract: a "Diff" button in an open row when `pane.changes` is set, showing `+added −removed`. It toggles a `pre` that fetches `/api/panes/<id>/diff` once per open: one `div` per line, class by prefix (`+`→add, `-`→del, `@@`→hunk, `diff `/`+++`/`---`→file), a "truncated" note, and 422 text shown as the error. Polling doesn't refetch it.
  - done: `cargo test -p octo-server web::tests::page`, plus a headless render

## Fresh session
- [ ] 7. Write `docs/decisions/0056-phone-screen-view.md` from `git diff` + `PLAN.md`, set "Amended by" on 0051, and update the README phone section
  - done: records shipped behavior and deviations; states that it wasn't tried on a real phone unless it was
- [ ] 8. Verify: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
