# ADR 0048: Codex approval prompts and hooks

Status: Accepted
Date: 2026-12-14
Extends: [ADR 0047](0047-codex-support.md) (Codex hook and resume),
[ADR 0046](0046-queued-prompts.md) (queued prompts)

## Context

With only `notify`, a Codex approval dialog was a quiet screen, so a queued prompt
could be typed into it, and a turn had no start.

## Options considered

- **Find the dialog on the screen** (chosen, always on): works for any `codex` pane,
  but depends on Codex's wording.
- **Codex's `hooks`, with trust passed per run** (chosen, on top): reports turns and
  requests exactly, but depends on a hash Codex doesn't document.
- `--dangerously-bypass-hook-trust`: trusts every hook, including a repository's.
- Persist trust in the user's `config.toml`: changes their file.

## Decision

**Screen guard.** `prompt::codex_approval` matches a known title followed by the choice
list. Codex panes are scanned at most every 100 ms; the result is kept in
`PaneState.screen_prompt` as `ActivityKind::Permission`, which already holds the queue.
A state change, or a hook report without activity, keeps it.

**Hooks gate: open.** Hooks can be turned on per run with no persisted trust and no
change to the user's files. `AgentHooks::Codex` now adds, besides `notify`, one
`-c hooks.<Event>=…` for `SessionStart`, `UserPromptSubmit`, `PreToolUse`,
`PermissionRequest`, `PostToolUse`, `Interrupt` and `Stop`, and a `-c hooks.state=…`
with each one's trust hash (SHA-256 of its definition as compact, key-sorted JSON,
with Codex's default timeout: 1 s for `Interrupt`, 600 s otherwise). This adds the
`sha2` dependency.

**State.** A pane given the hooks uses the ordinary tracker ([ADR 0003](0003-agent-state.md)).
A `codex` without them keeps ADR 0047's turn-end rule. `octo hook` tells a Codex hook
payload from a Claude one by its `turn_id`, and applies the title-turn filter to it.

No new state or event and no protocol change.

## Consequences

- If Codex changes how it hashes hooks, a hooked pane opens on `Hooks need review`.
  The screen guard matches that screen too (title plus `1. Review hooks`) and reports it
  as a `Hooks need review` permission prompt, so the queue waits. `OCTO_AGENT_HOOKS=off`
  avoids the screen.
- If the hooks don't run in a hooked pane but `notify` does (the user continues without
  trusting them, say), the first report turns the heuristics off and the pane shows
  waiting during later turns.
- A reworded dialog is not found. A dialog-like screen holds the queue until it changes.
- Both `Stop` and `notify` report the end of a turn.

## Checked

Against codex-cli 0.177.4 with a fake model server, driving the CLI: no review screen,
working on turn start, `Turn finished` at its end, a queued prompt held at a command
approval and sent once afterwards. `Interrupt` was trusted but not seen firing, and
resume was not rechecked. The network dialog was never captured; its title comes from
the Codex binary.

## Deviations from the plan

- Scanning is chosen by `PaneState.scan_prompts`, not by the tracker, since hooked
  panes are scanned too.
- Codex gives `Interrupt` a shorter default timeout than the plan's hash assumed; found
  by the run above.
