# Tasks: sidebar todo progress
Status: not started

- [ ] 1. Add `todo::compact`
  - edit: `crates/octo-tui/src/todo.rs` | read: `crates/octo-tui/src/todo.rs:10-58` (`bar`, `count`, `spans`), tests `:60-107`
  - contract: `pub fn compact(p: &TodoProgress, room: usize, theme: &Theme) -> Vec<Span<'static>>`: empty if `p.done >= p.total` or the count doesn't fit; `bar(p, 3)` in `theme.accent` + `" "` + count in `theme.muted`; drop the bar before the count. Width = sum of span widths ≤ `room`.
  - tests: unfinished fits whole; narrow drops bar; finished → empty; `room` < count → empty.
  - done: `cargo test -p octo-tui todo::`

- [ ] 2. One line-2 builder for both sidebar orders (after: 1)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1280-1294` (`sidebar_entry` head), `view.rs:1376-1384` (grouped line 2), `view.rs:1396-1410` (`sidebar_status`, `sidebar_detail`)
  - contract: `fn sidebar_line2(app: &App, info: &PaneInfo, bar: Span<'static>, indent: usize, total: usize) -> Line<'static>`: `[bar, " "*indent, compact.., " "?, status cut to the rest]`. The progress takes its room first (`total - 1 - indent`), the status gets what's left. `sidebar_detail` (indent 4, room `total-5` today) and the grouped line 2 (indent 2, room `total-3`) both call it; remove the duplicated code.
  - done: `cargo test -p octo-tui sidebar_`

- [ ] 3. Sidebar rendering tests (after: 2)
  - edit: `crates/octo-tui/src/view.rs` (tests module) | read: `view.rs:4039-4047` (`set_todos`), `view.rs:4878-4895` (buffer color test pattern), `view.rs:3255` (`render`)
  - contract: new tests:
    - `sidebar_shows_todo_progress_before_the_status`: 3/5 → contains `▰▱▱ 3/5` then the activity, in both `SidebarOrder::Created` and `Attention`
    - `sidebar_hides_a_finished_todo_list`: 5/5 → no `5/5` in the sidebar
    - `sidebar_cuts_the_status_before_the_progress`: narrow width keeps `3/5`
  - done: `cargo test -p octo-tui sidebar_`

## Fresh session
- [ ] 4. Amend ADR 0042 and update README
  - edit: `docs/decisions/0042-todo-progress.md` (add an "Amendment (date): sidebar" section replacing "Not in the sidebar"), `README.md` Features › Watching agents (mention progress)
  - done: records the shipped behavior and any deviations from `PLAN.md`; full Verify passes: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
