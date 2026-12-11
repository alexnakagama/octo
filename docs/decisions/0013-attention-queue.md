# ADR 0013: Attention queue (`state_since`, oldest-waiting jump, overview)

Status: Accepted
Date: 2026-12-11

## Context

With many agents, "which one has waited longest?" had no answer: `Ctrl-Space a`
went to the next waiting pane after the focused one, and nothing showed how long a
pane had been in its state.

## Decision

- `PaneInfo.state_since: u64` is a Unix epoch time in **milliseconds**, not a
  duration: `PaneUpdated` is sent only on change, so a duration would go stale.
  Client and daemon share a host, so they share a clock. `octo_protocol::now_ms()`
  provides it (0 if the clock is unreadable).
- It is set in one place, `PaneState::refresh`, only when the tracker reports a
  change (tick, hook, input and exit all pass through it); `start_pane` sets it for
  `Starting`. `PROTOCOL_VERSION` 7 → 8.
- It is not saved in the panes file: a restored pane starts counting when the
  daemon restarts.
- `Ctrl-Space a` now goes to the longest-waiting pane: waiting panes sorted by
  `(state_since, id)`; if the focused pane is in the list, the one after it
  (wrapping), otherwise the first. `n` is unchanged (next pane).
- `Ctrl-Space o` opens `Mode::Overview`, a centred list: waiting panes oldest first,
  then the others by id. Columns: id, name, state, age, `+a -d`, last non-blank line
  of the client's mirror. j/k/Up/Down move, Enter focuses and closes, Esc/q/o close.
- `octo_tui::age_label` formats ages (`42s`, `5m`, `3h`, `2d`; `-` when unknown; a
  clock that went backwards shows `0s`). `octo ls` reuses it for a `FOR` column;
  `ls --json` gains `state_since` (ms) with no separate schema (ADR 0012).

## Deviations from the plan

- No change to the main loop: it already redraws every 100 ms, so ages advance
  while the overview is open.
