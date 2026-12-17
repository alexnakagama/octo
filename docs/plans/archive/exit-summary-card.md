Status: done 2026-12-17

# Exit summary card
**Goal:** When an agent exits, its pane dims the last screen and shows a centered card with the exit status and how long it ran, instead of a dead terminal.
**ADR:** new `0075-exit-summary-card.md`; builds on [0003](../../decisions/0003-agent-state.md), [0023](../../decisions/0023-welcome-and-dialogs.md)
## Decisions
- New `PaneInfo.spawned_at: u64` (epoch ms, `0` = unknown), set by `octo-core` at spawn. `PROTOCOL_VERSION` 26 → 27 (postcard has no optional trailing fields).
- Card content: only the exit status and the duration (user choice). `✔ finished` (`ok`), `✘ exit code N` (`error`), `✘ killed by signal` (`error`, code `None`); `ran 42m · exited 3m ago`.
- Duration = `state_since - spawned_at` (exit time minus spawn), formatted with `age_label`. Omitted when `spawned_at == 0`.
- Last screen stays visible with `Modifier::DIM` on every cell (new `TermView::dim(bool)`); the card is drawn on top with `overlay_block` + `Clear`.
- The card hides while the pane is scrolled back (`scroll_offset() > 0`), being selected in, or searched, so the output can still be read. No new key.
- One hint line inside the card: `{prefix} x close` (the only action on an exited pane today, app.rs:3523-3528).
- Tiles too small for the card (< 24×5 inner) skip it; the header already shows the exit code.
## Assumptions
- ⚠ A restored pane gets `spawned_at` = its respawn time, so "ran" counts from the restore, not the original spawn.
- Overview cards and the phone view (web.rs) don't get the card; only `draw_pane` does.
- Dimming the agent's output is fine even though chrome-only theming is the rule: DIM is a modifier, not a theme color.
## Touches
- `crates/octo-protocol/src/{lib.rs,messages.rs}`, `crates/octo-core/src/{engine.rs,pane.rs}` (modify)
- `crates/octo-server/src/{notify.rs,push.rs}`, `crates/octo/src/main.rs` (test literals)
- `crates/octo-tui/src/{widget.rs,view.rs,status.rs,app.rs}` (modify)
- `docs/decisions/0075-exit-summary-card.md` (new), `docs/agents.md` if it describes exited panes
## Risks
- ~17 `PaneInfo { .. }` literals across 9 files must gain the field; `cargo build --all-targets` finds them all.
- `DIM` renders poorly on some terminals (no-op or very faint); acceptable, the card still reads.
