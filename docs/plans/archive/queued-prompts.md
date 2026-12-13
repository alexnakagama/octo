Status: done 2026-12-13
# Queued prompts
**Goal:** type the next message for an agent while it works; the daemon holds it and
sends it as soon as the agent's turn ends, so nobody has to watch for that moment.
**ADR:** none yet (write `docs/decisions/0046-queued-prompts.md` at the end). Builds on
0016 (activity), 0029 (overview reply), 0030 (inline inputs), 0012 (`octo send`).

## Decisions
- Queue lives in the daemon (`PaneState`), not the TUI — survives detach, works from
  `octo send --queue`, one source of truth for every attached client.
- FIFO, one item per turn: deliver the head, the rest wait for the next turn end.
- Deliver when state is `Waiting` or `Idle` **and** activity kind is not `Permission` —
  never type into a permission prompt. `Starting`/`Working` hold; `Exited` drops the queue.
- Delivery = bracketed paste (`ESC[200~…ESC[201~`), then `\r` on a later tick
  (`enter_at`, ≥1 tick = 250 ms), same shape as the TUI's `pending_enter` and `octo send`.
  If the screen has no bracketed paste, hold (don't split lines into many submits).
- Delivery is checked in `Engine::hook` (after activity is applied — `refresh` clears it
  first), in `Engine::tick`, and right after `Engine::queue` (queueing to an idle agent
  sends now). All under the pane lock (ADR 0002 rule).
- Delivered text counts as user input (`tracker.on_input`) so `Waiting` is acknowledged.
- Wire: `PaneInfo.queued: Vec<String>`, `ClientMsg::Queue { pane, text }`,
  `ClientMsg::ClearQueue { pane }`. `PROTOCOL_VERSION` 18 → 19.
  Rejected: `SetQueue { items }` (races with delivery: could re-add a sent item).
- TUI: replying to a `Working` agent opens the reply box in queue mode instead of
  refusing; palette gets "Queue prompt" (focused agent) and "Clear queue". Badge `✉N`.

## Assumptions
- Not persisted across daemon restart (like activity, ADR 0016).
- No per-item edit/remove in v1; "Clear queue" only. ⚠ check with user if they want more.
- Shells are refused (no turn end to wait for).
- ⚠ Agents without hooks reach `Waiting` by heuristics only; a permission prompt there
  isn't detectable, so a queued prompt could be typed into it. Accepted, documented.

## Touches
- `crates/octo-protocol/src/{lib.rs,messages.rs}` (modify)
- `crates/octo-core/src/{term.rs,pane.rs,engine.rs}` (modify)
- `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` (modify)
- `crates/octo/src/main.rs` (modify)
- `crates/octo-tui/src/{app.rs,commands.rs,view.rs,help.rs}` (modify)

## Risks
- Delivery racing a hook: `Stop` hook → `Waiting` → paste, then a late `PreToolUse` from
  the same turn flips to `Working`. Paste is still correct (agent idle at prompt); just
  ensure `enter_at` survives the state flip.
- Claude Code may need the Enter delay longer than one tick on slow machines; keep the
  delay a const so it's easy to tune.
