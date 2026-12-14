# Codex support tier 2: turn start and approval prompts
**Goal:** `codex` panes show an approval dialog as a permission wait, and a queued prompt
is never typed into it. If Codex's `hooks` feature works without user setup, report turn
starts and tool calls from it too.
**ADR:** extends [0047](../../decisions/0047-codex-support.md), [0046](../../decisions/0046-queued-prompts.md); new 0048.

## Decisions
- **Screen guard always ships.** Codex panes scan the visible screen for the approval
  dialog and set `ActivityKind::Permission`. `PaneState::deliver` already holds the queue
  on that (pane.rs:124-131), so the guard needs no change to the queue.
- The detected prompt lives in a `PaneState` field. `refresh` (pane.rs:95-104) restores it
  instead of clearing `activity`, and `Engine::hook` keeps it when the payload has no
  activity. Otherwise going quiet into Waiting would wipe it.
- Only panes judged Codex (`reports_only_turn_ends`, engine.rs:1401-1412) are scanned,
  so Claude and shell panes pay nothing.
- **The hooks route depends on task 1.** Ship tasks 5–7 only if Codex hooks can be
  turned on per run (through `-c` or env) with no persisted trust and no change to the
  user's files. If they need trust, stop after task 4, and record that and the reason in
  ADR 0048.
- No new `AgentState` and no `HookEvent` variant: Permission stays an `Activity`, as it
  is for Claude. No protocol change, no `PROTOCOL_VERSION` bump.

## Assumptions (task 1 confirms or corrects; write the findings here)
- ⚠ Codex's approval dialog has stable, recognizable text on the visible screen (for
  example a question line plus a choice list). Capture it from at least the exec, patch
  and network approval kinds.
- ⚠ Codex `hooks` offers events for turn start and for before/after a tool runs, and
  may offer one for permission requests. Payload format, and how it is delivered
  (stdin or argv), are unknown.
- ⚠ A hooks config passed with `-c` may still need trust. That decides the gate above.
- If hook payloads use Claude's keys (`tool_name`, `tool_input`, `session_id`), hook.rs
  `activity()` can be reused as is.

## Touches
- `crates/octo-core/src/prompt.rs` (new), `crates/octo-core/src/lib.rs`, `pane.rs`,
  `agent.rs`, `engine.rs` (modify)
- Conditional: `crates/octo-core/src/profile.rs`, `crates/octo/src/hook.rs` (modify)
- `docs/agents.md`, `docs/decisions/0048-codex-approvals.md` (new)

## Risks
- Screen matching breaks when Codex rewords its dialog. Keep the patterns in one place
  and test them against captured screens. If nothing matches, the pane falls back to
  tier-1 behavior.
- A false positive (the agent prints dialog-like text) only holds the queue and shows
  permission until the screen changes. That is safe, but noisy.
- Calling `emulator.text(false)` on every output chunk costs time. Scan at most every
  ~100 ms, or only when the tracker goes quiet.
- Codex isn't installed on this machine. Task 1 installs it (`npm i -g @openai/codex`)
  and needs a fake model server like tier 1's; that server wasn't kept in the repo.
