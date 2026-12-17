# Tasks: exit summary card
Status: not started

- [ ] 1. Add `spawned_at` to `PaneInfo` and bump the protocol
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` | read: `crates/octo-protocol/src/messages.rs:365-407`, `:820-845`
  - contract: `pub spawned_at: u64` after `state_since`, doc "When the pane was spawned, Unix epoch ms; 0 if unknown"; `PROTOCOL_VERSION = 27`
  - done: `cargo test -p octo-protocol`
- [ ] 2. Set it at spawn in the engine; fix core test literals
  - edit: `crates/octo-core/src/engine.rs`, `crates/octo-core/src/pane.rs` | read: `crates/octo-core/src/engine.rs:738-760`, `crates/octo-core/src/pane.rs:398-420`
  - contract: one `now_ms()` value feeds both `state_since` and `spawned_at`; state changes never touch `spawned_at` (test next to `hook_state_change_moves_state_since_forward`, engine.rs:2477)
  - done: `cargo test -p octo-core spawned_at`
- [ ] 3. Fix remaining `PaneInfo` literals outside the TUI (`spawned_at: 0`)
  - edit: `crates/octo-server/src/notify.rs:191,265`, `crates/octo-server/src/push.rs:313`, `crates/octo/src/main.rs:854`
  - done: `cargo build --all-targets -p octo-server -p octo`

--- session cut: protocol/core -> tui ---

- [ ] 4. Add a dim option to `TermView`
  - edit: `crates/octo-tui/src/widget.rs` | read: `crates/octo-tui/src/widget.rs:20-58`, `:91-140`
  - contract: `pub fn dim(self, on: bool) -> Self`; adds `Modifier::DIM` to every drawn cell, selection/match styles unaffected
  - done: `cargo test -p octo-tui widget::tests::dim`
- [ ] 5. Fix TUI test literals (`spawned_at: 0`)
  - edit: `crates/octo-tui/src/status.rs:572`, `crates/octo-tui/src/app.rs:3882,3916,4482,4508,4922,5710`, `crates/octo-tui/src/view.rs:3586,3738,5662`
  - done: `cargo build -p octo-tui --all-targets`
- [ ] 6. Card text: pure fn for its lines
  - edit: `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/view.rs:503-510` (`state_age`), `crates/octo-tui/src/age.rs:3-5`
  - contract: `fn exit_card_lines(info: &PaneInfo, now_ms: u64, prefix: &str, theme: &Theme) -> Vec<Line<'static>>`; `None` code → "killed by signal"; no "ran" when `spawned_at == 0`
  - done: `cargo test -p octo-tui exit_card_lines`
- [ ] 7. Draw dimmed screen + centered card in `draw_pane`
  - edit: `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/view.rs:1664-1700`, `:1795-1822`, `:791-795` (`overlay_block`), `:725` (`Clear`)
  - contract: card shown iff `state.is_exited()` && no selection && no search on this pane && `mirror.scroll_offset() == 0` && inner fits 24×5; dims `TermView` under the same condition
  - done: `cargo test -p octo-tui exit_card` (render with `drawn`/`row_text`, view.rs:5580,5716: shows for code 0/1/signal, hidden when scrolled, hidden in a tiny tile)

## Fresh session
- [ ] 8. Write `docs/decisions/0075-exit-summary-card.md` from `git diff` + `PLAN.md`; update `docs/agents.md` if it describes exited panes
  - done: records shipped behavior and deviations; Verify from CLAUDE.md passes
