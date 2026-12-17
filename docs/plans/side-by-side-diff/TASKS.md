# Tasks: side-by-side diff
Status: not started

- [ ] 1. Record each removed/added row's partner in the parser
  - edit: `crates/octo-tui/src/review.rs` | read: `crates/octo-tui/src/review.rs:63-75`, `crates/octo-tui/src/review.rs:250-330`
  - contract: `Parsed.partner: HashMap<usize, usize>`, both directions; filled inside the `pair` closure of `words()` (or a sibling fn with the same run walk), even when `changed_words` returns `None`
  - done: `cargo test -p octo-tui review::`, with new tests: runs of 2-removed/1-added and 1/3 pair only the leading rows; `\ No newline` doesn't break a run

- [ ] 2. Add split state to `DiffView` (after: 1)
  - edit: `crates/octo-tui/src/app.rs` | read: `crates/octo-tui/src/app.rs:331-480`
  - contract: `pub split: bool` on `DiffView`; `shown_rows()` skips a `Removed` row that has a partner when `split`; `fn set_split(&mut self, on: bool, page: usize)` rebuilds `visible`, moves a hidden cursor/anchor to its partner, then `move_to`
  - done: `cargo test -p octo-tui diff_split`

- [ ] 3. Draw the split layout (after: 2)
  - edit: `crates/octo-tui/src/diff.rs` | read: `crates/octo-tui/src/diff.rs:18-250`, `crates/octo-tui/src/view.rs:427-462`
  - contract: `draw` delegates to `fn draw_split(...)` (same args) when `diff.split`; each side: number (`old` or `new`) + sign + `code_spans` cut to half the width by `view::truncate`; divider `│` in `theme.border`; row tint per side (`ROW_TINT`); headers/hunks/selection span the full width
  - done: `cargo test -p octo-tui diff::tests` with TestBackend cases: a pair, an unpaired removed row, an unpaired added row, a context row, a truncated long line

--- session cut: rendering -> wiring ---

- [ ] 4. Toggle and auto default in the app
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/help.rs` | read: `crates/octo-tui/src/app.rs:1393-1430`, `crates/octo-tui/src/app.rs:3272-3330`, `crates/octo-tui/src/view.rs:1710-1725`
  - contract: `pub enum DiffSplit { Auto, On, Off }` in `app.rs`, `App.diff_split: DiffSplit` (default `Auto`); `open_diff` keeps `split` from `shown` on refresh, otherwise On→true, Off→false, Auto→code-area width (from `diff_areas`) ≥ 120; `w` in `on_key_diff` calls `set_split(!split, page)`; help row `("w", "side by side")` beside `("v", "mark viewed")`
  - done: `cargo test -p octo-tui diff_split`

- [ ] 5. `diff_split` config key
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `crates/octo-tui/src/lib.rs` | read: `crates/octo/src/config.rs:20-130`, `crates/octo/src/config.rs:330-350`, `crates/octo/src/config.rs:560-600`, `crates/octo-tui/src/lib.rs:70-80`, `crates/octo-tui/src/lib.rs:150-160`
  - contract: raw `diff_split: Option<String>`; `"auto" | "on" | "off"`, anything else is a config error that names the key; `Options.diff_split: DiffSplit` → `app.diff_split` (`lib.rs:157`), passed in at `main.rs:463`
  - done: `cargo test -p octo config::`, with tests for the default, each value and an invalid value

- [ ] 6. Full check and a look by hand (after: 4, 5)
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`; then `cargo run -p octo -- --session split-test`, open a diff at more than and less than 120 columns, press `w`, comment on a paired row; `octo --session split-test kill-server`

## Fresh session
- [ ] 7. Write `docs/decisions/0072-side-by-side-diff.md` from `git diff` + `PLAN.md`
  - done: records shipped behavior (pairing, new-side comments, auto threshold, config key) and deviations from `PLAN.md`
