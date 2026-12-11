# Tasks: attention queue
Status: not started

- [ ] 1. Add `state_since` and set it on state change
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs`, `crates/octo-core/src/pane.rs`, `crates/octo-core/src/engine.rs` (signature + its only producer, kept together)
  - read: `messages.rs:102-119`, `pane.rs:56-60`, `engine.rs:349-358`, `engine.rs:533-562`
  - contract: `PaneInfo { .., pub state_since: u64 }` (Unix ms, doc comment); `pub fn now_ms() -> u64` in octo-protocol (`SystemTime` since `UNIX_EPOCH`, 0 on error; no unwrap); `refresh` sets `info.state_since = now_ms()` only when `evaluate` returns `Some`; `start_pane` sets it; `PROTOCOL_VERSION = 8`
  - test: engine test that a hook state change moves `state_since` forward (pattern: `hooks_drive_state`, engine.rs:938)
  - done: `cargo test -p octo-core engine::`

- [ ] 2. Fix `PaneInfo` literals in the other crates (after: 1)
  - edit: `crates/octo-server/src/notify.rs:160`, `crates/octo-tui/src/app.rs:792`, `crates/octo-tui/src/view.rs:477,513,610`, `crates/octo/src/main.rs:618` (one mechanical field add, `state_since: 0`)
  - done: `cargo test --workspace --no-run`

--- session cut: core -> tui ---

- [ ] 3. Age label and last-line helpers
  - edit: `crates/octo-tui/src/lib.rs` (or a new `crates/octo-tui/src/age.rs`, re-exported), `crates/octo-tui/src/mirror.rs`
  - read: `mirror.rs:15-60`
  - contract: `pub fn age_label(since_ms: u64, now_ms: u64) -> String` → `"42s"`, `"5m"`, `"3h"`, `"2d"` (saturating; `since_ms == 0` → `"-"`); `PaneMirror::last_line(&self) -> Option<String>` returns the last non-blank row of the live screen, trimmed (the scroll offset is ignored)
  - done: `cargo test -p octo-tui age` and `cargo test -p octo-tui mirror::`

- [ ] 4. `Ctrl-Space a` goes to the longest-waiting pane
  - edit: `crates/octo-tui/src/app.rs`
  - read: `app.rs:500-521`, `app.rs:676-741`, tests `app.rs:786-830`
  - contract: `fn waiting_by_age(&self) -> Vec<PaneId>` (`needs_attention`, sorted by `(state_since, id)`); `focus_next_waiting` uses it as described in PLAN; the flash text stays the same when the list is empty
  - test: three waiting panes with different `state_since` are visited oldest-first and wrap around; a focused non-waiting pane jumps to the oldest
  - done: `cargo test -p octo-tui app::tests::waiting`

- [ ] 5. Overview mode: state and keys (after: 4)
  - edit: `crates/octo-tui/src/app.rs`
  - read: `app.rs:119-136` (Mode), `app.rs:541-555` (on_key), `app.rs:743-` (`on_key_spawn` pattern)
  - contract: `Mode::Overview { selected: usize }`; `pub fn overview_order(&self) -> Vec<PaneId>` (waiting by age, then the rest by id); prefix `o` opens it with `selected` at the focused pane; `on_key_overview`: j/k/Up/Down clamp, Enter sets `focused` → `Mode::Normal`, Esc/q/o → Normal; a pane removed while the overview is open clamps `selected`
  - test: open, move, Enter focuses the right pane; Esc leaves focus unchanged
  - done: `cargo test -p octo-tui app::tests::overview`

- [ ] 6. Draw the overview and the hints (after: 3, 5)
  - edit: `crates/octo-tui/src/view.rs`
  - read: `view.rs:90-106` (draw), `view.rs:283-410` (draw_status hints), `view.rs:410-450` (draw_spawn_menu)
  - contract: `fn draw_overview(f: &mut Frame, app: &App, selected: usize)` as a centred overlay (~80% width); a row is `id name state age +a/-d last_line`, with the last line truncated to fit; the selected row is highlighted; the prefix hints add `o overview` and rename `a` to "oldest waiting"; the status line in Overview mode shows its keys
  - test: a `TestBackend` render containing the pane name, `"waiting"`, an age and the last line (pattern: `draws_the_diff_view`, view.rs:570)
  - done: `cargo test -p octo-tui view::`

- [ ] 7. Keep the ages current while the overview is open
  - edit: `crates/octo-tui/src/lib.rs` (main `select!` loop)
  - contract: while `Mode::Overview` is active (or always, if cheap), redraw at least once a second; there's no new protocol traffic
  - done: `cargo build -p octo-tui`, then the manual check in task 9

--- session cut: tui -> cli ---

- [ ] 8. Age column in `octo ls`
  - edit: `crates/octo/src/main.rs:488-512`
  - contract: header `ID NAME STATE FOR COMMAND`; `FOR` = `octo_tui::age_label(p.state_since, now_ms())`, width 5; the `--json` path is unchanged
  - done: `cargo test -p octo`

- [ ] 9. Verify and try it by hand
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`; then `cargo run -p octo -- --session aq` with 3 shells, put two of them in waiting state at different times, and check `Ctrl-Space a`, `Ctrl-Space o` and `octo --session aq ls`; finish with `octo --session aq kill-server`

## Fresh session
- [ ] 10. Write `docs/decisions/0013-attention-queue.md` from `git diff` + `PLAN.md`; add it to the ADR list and the Scripting/Agent state paragraphs in `docs/architecture.md`; add the age column to the `ls` docs, if there are any
  - done: records the shipped behavior and any deviations from `PLAN.md`
