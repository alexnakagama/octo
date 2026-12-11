Status: done 2026-12-11
# Attention queue
**Goal:** With many agents, show how long each has been in its state and let you jump
to the one that has waited longest: a `state_since` field, `Ctrl-Space a` ordered by
wait time, an overview list (`Ctrl-Space o`), and an age column in `octo ls`.
**ADR:** [0013](../../decisions/0013-attention-queue.md)

## Decisions
- `PaneInfo.state_since: u64`: Unix epoch **milliseconds**, set by the server whenever
  the state changes. A wall-clock time, not a duration, because `PaneUpdated` is sent
  only on change, so a duration would go stale. The client and daemon share a host, so
  they share a clock.
- Set it in exactly one place: `PaneState::refresh` (pane.rs:56-60), only when
  `tracker.evaluate` returns `Some`. Every state change (tick, hook, input, exit) goes
  through it. `start_pane` sets it to "now" for `Starting`.
- `PROTOCOL_VERSION` 7 → 8 (new field; postcard isn't self-describing).
- Re-point `Ctrl-Space a` instead of adding `n`: `n` already means next pane
  (app.rs:692), and `a` already means next waiting (app.rs:708). The new order: waiting
  panes sorted by `state_since` ascending (ties by id). If the focused pane is in that
  list, go to the one after it (wrapping); otherwise go to the first.
- Overview is a new `Mode::Overview { selected }` drawn as a centred list, following the
  `draw_spawn_menu` pattern (view.rs:410). Rows are sorted like `a` (waiting, oldest
  first), then the other panes by id. Columns: id, name, state, age, `+a -d` changes,
  last non-blank line of the client's mirror. Keys: j/k/Up/Down move, Enter focuses
  and closes, Esc/q/o close.
- The age is formatted by `octo_tui::age_label`, which `octo ls` reuses too (`octo`
  already depends on `octo-tui`).

## Assumptions
- ⚠ Changing what `a` does (from "next waiting after the focused pane" to "oldest
  waiting first") is fine: with one waiting pane it behaves the same.
- A restored pane's `state_since` is the time the daemon restarted. It is not saved
  in the panes file.
- `ls --json` gains `state_since` (ms) automatically. That's acceptable (ADR 0012: no
  separate schema).
- A clock going backwards shows as age `0s` (saturating subtraction).

## Touches
- `crates/octo-protocol/src/{messages.rs,lib.rs}` (modify)
- `crates/octo-core/src/{pane.rs,engine.rs}` (modify)
- `crates/octo-tui/src/{app.rs,view.rs,mirror.rs,lib.rs}` (modify)
- `crates/octo/src/main.rs`, `crates/octo-server/src/notify.rs` (modify; `ls` and test constructors)

## Risks
- Every `PaneInfo { .. }` literal breaks: notify.rs:160, view.rs:477/513/610,
  app.rs:792, main.rs:618 (all tests). Task 2 fixes them.
- The overview has to redraw about once a second so the ages advance. Check whether the
  main loop redraws without events; if it doesn't, the ages are frozen until the next
  event.
