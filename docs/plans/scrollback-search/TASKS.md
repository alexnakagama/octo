# Tasks: Search in scrollback
Status: not started

- [ ] 1. Match a query against one screen row
  - edit: `crates/octo-tui/src/search.rs` (new), `crates/octo-tui/src/lib.rs` (`mod search;`) | read: `crates/octo-tui/src/select.rs:133-178`
  - contract: `Query::new(text: &str) -> Option<Query>` — `None` if empty; smart case, folded per char
  - contract: `Query::row_matches(&self, screen: &vt100::Screen, row: u16) -> Vec<Range<u16>>` — cell columns; non-overlapping; blank cells are spaces; wide chars whole
  - done: `cargo test -p octo-tui search::`
- [ ] 2. Find every match in a pane's history
  - edit: `crates/octo-tui/src/mirror.rs` | read: `crates/octo-tui/src/mirror.rs:53-85`
  - contract: `PaneMirror::find(&mut self, query: &Query) -> Vec<Hit>`, `Hit { line: usize, col: u16 }` in `search.rs` — line 0 is the oldest; ordered; steps a page at a time without cloning; restores the scroll offset
  - done: `cargo test -p octo-tui mirror::`
- [ ] 3. Draw matches in `TermView`
  - edit: `crates/octo-tui/src/widget.rs` | read: `crates/octo-tui/src/widget.rs:12-114`
  - contract: `TermView::matches(self, Option<Matches<'a>>)`, `Matches { query: &'a Query, current: Option<(u16, u16)>, style: Style, current_style: Style }` — `current` is (row, col), styled only if a match starts there; selection still toggles on top
  - done: `cargo test -p octo-tui widget::`

--- session cut: search and drawing -> app ---

- [ ] 4. Add the search state and typing to scroll mode (after: 2)
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/search.rs` | read: `crates/octo-tui/src/app.rs:1992-2024`, `:2614-2667`, `:2174-2184`, `:4825-4895`
  - contract: `App.search: Option<Search>`; `Search { text: String, typing: bool, origin: usize, query: Option<Query>, current: Option<(u16, u16)>, count: Option<(usize, usize)> }`
  - contract: `/` opens it empty with `origin` = scroll offset; each edit searches again from `origin`; no match returns to `origin`
  - contract: Enter ends typing, or drops the search if empty; Esc drops it and restores `origin`; paste adds one line of text; `leave_scroll` clears it
  - done: `cargo test -p octo-tui app::tests::search`
- [ ] 5. Move between matches (after: 4)
  - edit: `crates/octo-tui/src/app.rs` | read: `crates/octo-tui/src/app.rs:1044-1053`, `:2555-2610`
  - contract: `n` older, `N` newer, wrapping; count is (position from the newest, total); a visible match doesn't move the view, else it is centered
  - contract: line/page/wheel scrolling, `g`/`G` and `Snapshot` clear `current` and `count`, keep the query; Esc with a search only drops it
  - done: `cargo test -p octo-tui app::tests::search`
- [ ] 6. Show the search in the status line and the pane (after: 3, 5)
  - edit: `crates/octo-tui/src/status.rs`, `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/status.rs:44-49`, `:94-112`, `:228-237`, `crates/octo-tui/src/view.rs:1434-1437`
  - contract: typing: badge ` SEARCH `, then `/text▏` and the count or `no matches`; after: ` SCROLL +o/l · 3/17 ` with `n/N` and `esc` hints; otherwise add a `/` hint to scroll mode
  - contract: focused pane only; matches on `theme.selection`, the current one `on_accent` on `accent`
  - done: `cargo test -p octo-tui status:: && cargo test -p octo-tui view::`

## Fresh session
- [ ] 7. Try it in a throwaway session with Claude Code, Codex and a shell with long output
  - done: `cargo run -p octo -- --session search-test`, then `cargo run -p octo -- --session search-test kill-server`
- [ ] 8. Write `docs/decisions/0036-scrollback-search.md` from `git diff` + `PLAN.md`; add the keys to `docs/agents.md` (near `:148`) and a line to `docs/architecture.md` (near `:177`)
  - done: records shipped behavior and deviations; `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` passes
