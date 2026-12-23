# Tasks: board view
Status: not started

Paths are under `crates/octo-tui/src/`.

- [ ] 1. Add the column model with tests for every rule in PLAN.md
  - edit: `board.rs` (new), `lib.rs`, `app.rs` (make `is_shell` `pub(crate)`) | read: `files.rs:1-64`, `app.rs:340-345`
  - contract: `enum Column { Working, NeedsYou, Review, PrOpen, Merged }` (`Copy`, `Ord`), `Column::ALL: [Column; 5]`, `Column::title(self) -> &'static str`, `Column::of(&PaneInfo) -> Option<Column>`
  - done: `cargo test -p octo-tui board`
- [ ] 2. Register the command and mode, with a placeholder draw
  - edit: `commands.rs`, `app.rs`, `view.rs`, `status.rs` | read: `commands.rs:90-100`, `app.rs:142-228`, `app.rs:4245-4257`, `view.rs:660-680`, `view.rs:843-866`, `status.rs:77-104`, `status.rs:410-445`
  - contract: `Command::Board` (key `B`, label "board", title "Board") after `C::Overview` in `GROUPS`; `Mode::Board { selected: Option<PaneId> }`; badge `BOARD`; `fn draw_board(f: &mut Frame, app: &App, selected: Option<PaneId>)`
  - done: `cargo test -p octo-tui commands && cargo test -p octo-tui status_badge`
- [ ] 3. Settle columns and list the board's contents
  - edit: `app.rs` | read: `app.rs:688-730`, `app.rs:1210-1218`, `app.rs:2026-2040`
  - contract: `PaneEntry.column: Option<Column>`, set in `new` and `settle` (`NeedsYou` at once); `App::board_columns(&self) -> [Vec<PaneId>; 5]`; `App::board_quiet(&self) -> (usize, usize)` = idle, exited (no shells)
  - done: `cargo test -p octo-tui board`
- [ ] 4. Handle keys: movement, open, close
  - edit: `app.rs` | read: `app.rs:2158-2185`, `app.rs:2896-2920`, `app.rs:1099-1123`
  - contract: `on_key_board(&mut self, key: KeyEvent, selected: Option<PaneId>) -> Vec<Action>`; `App::board_selected(&self, Option<PaneId>) -> Option<PaneId>` falls back to the first card; `j`/`k` in column, `h`/`l` skip empty columns and clamp the row, arrows alike; Enter = `show` + Normal; `q`/`B`/Esc close
  - done: `cargo test -p octo-tui board`
- [ ] 5. Add the stage keys `v` `m` `P` `f` (after: 4)
  - edit: `app.rs` | read: `app.rs:4035-4042`, `app.rs:4301-4335`, `app.rs:1975-1990`
  - contract: `show(id)`, `Mode::Normal`, then `run_command(Diff | Merge | PullRequest | FollowUp)`; missing worktree or PR flashes and stays on the board
  - done: `cargo test -p octo-tui board`

--- session cut: app -> view ---

- [ ] 6. Draw the columns and cards (after: 3)
  - edit: `view.rs`, `board.rs` | read: `view.rs:3300-3353`, `view.rs:3589-3745`, `view.rs:416-465`, `view.rs:1531-1550`
  - contract: `board::layout(area: Rect, lens: [usize; 5], selected: Option<(usize, usize)>) -> Option<Vec<(usize, usize, Rect)>>` (column, row, card); `None` under 24 cells a column or 8 rows. Heading `title n`; 4-row card: glyph, name, age / activity / PR label or branch, `+I −D`; the selected column scrolls, cut ones show `+n more`; footer `3 idle, 1 exited`
  - done: `cargo test -p octo-tui board`
- [ ] 7. Draw the narrow list and the empty state (after: 6)
  - edit: `view.rs` | read: `view.rs:3419-3505`
  - contract: one row per card under headings of non-empty columns, selection kept visible; no cards -> `No agents on the board`, footer still shown
  - done: `cargo test -p octo-tui board`
- [ ] 8. Handle the mouse (after: 7)
  - edit: `view.rs`, `app.rs` | read: `view.rs:163-227`, `view.rs:262-268`, `app.rs:3256-3270`, `app.rs:3398-3410`
  - contract: `Target::BoardCard(PaneId)`, `Target::BoardOutside`; click a card = open it, elsewhere above the status line = nothing; wheel = `j`/`k`
  - done: `cargo test -p octo-tui board`
- [ ] 9. Add status hints and the help section (after: 5)
  - edit: `status.rs`, `help.rs` | read: `status.rs:437-441`, `help.rs:50-60`
  - contract: hints `←↑↓→ choose, enter focus, v diff, m merge, P pr, f follow-up, esc close`; help section "Board" with the same keys
  - done: `cargo test -p octo-tui help && cargo test -p octo-tui status`

## Fresh session
- [ ] 10. Write `docs/decisions/0091-board-view.md` from `git diff` + `PLAN.md`; update docs
  - edit: `docs/decisions/0091-board-view.md` (new), `README.md`, `docs/architecture.md` | read: `README.md:58-64`, `README.md:193-207`, `docs/architecture.md:20-54`
  - done: ADR records shipped behavior and deviations; README has the feature bullet and `B` in the keys table; full Verify from `CLAUDE.md` passes
