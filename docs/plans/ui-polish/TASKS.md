# Tasks: UI polish
Status: not started

All code is in `crates/octo-tui/src/view.rs`; line numbers are from before task 1.

- [ ] 1. Make truncation width-aware and add the shared text helpers
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:248-256`, `crates/octo-tui/src/age.rs:1-17`
  - contract: `truncate(s: &str, max: usize) -> String` — same signature, measures display columns (`Span::width`), result never wider than `max`
  - contract: `truncate_start(s: &str, max: usize) -> String` — keeps the tail, leading `…`; `max == 0` gives `""`
  - contract: `state_age(info: &PaneInfo) -> String` — `age_label` against `now_ms()`; `""` when `state_since == 0`
  - done: `cargo test -p octo-tui view::tests::truncate` (new tests: ASCII, wide chars, `max` 0 and 1)
- [ ] 2. Rework the pane header (after: 1)
  - edit: `view.rs` | read: `view.rs:578-624`, tests `1506-1526`, `1693-1711`
  - contract: left is `▌` or space, glyph, name, ` · state age`, ` (code)`, ` · activity`; glyph and name stay in their current columns
  - contract: place is drawn in its own right-aligned rect, ≤ `width / 3`, one space from the edge; dropped if it would touch the text before the activity
  - contract: focused = accent `▌` + bold name; unfocused = space + `theme.tab`, not bold
  - done: `cargo test -p octo-tui view::tests::header` (new tests: long activity keeps the branch, narrow header drops it, focus cue)
- [ ] 3. Give sidebar entries a uniform height and an activity line (after: 1)
  - edit: `view.rs` | read: `view.rs:459-559`, tests `1714-1744`, `1932-1996`
  - contract: `sidebar_density(n: usize, height: u16) -> (u16, u16)` — (entry height, gap): `(2,1)` if `3n-1` fits, `(2,0)` if `2n` fits, else `(1,0)`; replaces `sidebar_entry_height`
  - contract: `sidebar_rows` signature unchanged and still the one source for drawing and hit-testing; keeps scrolling to the focused entry
  - contract: line 2 is text in `muted` (`waiting` for `ActivityKind::Permission`), age right-aligned in `muted`; age always kept, text shrinks
  - contract: `sidebar_entry` returns only line 1 when the height is 1
  - done: `cargo test -p octo-tui sidebar` (update row numbers; new tests: three densities, activity over title, age at the right edge)
- [ ] 4. Mark the divider next to the focused tile (after: 2)
  - edit: `view.rs` | read: `view.rs:63-102`, `272-276`, `crates/octo-tui/src/split.rs:33-40`, tests `1417-1428`, `2063-2092`
  - contract: `divider_cell(rect: Rect, y: u16, focused: Option<Rect>) -> (&'static str, bool)` — `("▌", true)` / `("▐", true)` beside the focused tile's rows, else `("│", false)`
  - contract: `true` draws in `theme.accent`, `false` in `theme.border`; `divider_areas` and `hit` unchanged
  - done: `cargo test -p octo-tui divider` (new tests: focus left, focus right, stacked pair beside a full-height tile marks only the focused rows)
- [ ] 5. Try it by hand and run Verify
  - contract: `cargo run -p octo -- --session ui-polish`; check 1, 2 and many agents, a narrow terminal, `default` and `catppuccin-latte`; click sidebar rows; then `octo --session ui-polish kill-server`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`

## Fresh session
- [ ] 6. Write `docs/decisions/0021-ui-polish.md` from `git diff` + `PLAN.md`, and update the docs it affects
  - edit: `docs/decisions/0021-ui-polish.md` (new), `docs/decisions/0019-themes.md`, `docs/agents.md:39-42`
  - contract: 0019 points to 0021 for sidebar rows; `agents.md` says activity also shows in the sidebar
  - done: records shipped behavior and deviations from `PLAN.md`
