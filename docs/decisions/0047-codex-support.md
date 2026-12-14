# ADR 0047: Codex hook and resume

Status: Accepted
Date: 2026-12-14
Extends: [ADR 0003](0003-agent-state.md) (agent state),
[ADR 0008](0008-session-restore.md) (session restore)

## Context

`codex` panes were judged by output alone and lost their conversation on a daemon
restart. Claude panes had neither problem, with no setup by the user.

## Options considered

- **Override `notify` on the command line** (chosen): needs no setup and touches no
  file.
- Codex's `hooks` feature: needs persisted hook trust. Not explored.
- Ask the user to edit `config.toml`: state only for those who do it.

## Decision

**Hook.** A new `AgentHooks::Codex`, used by the built-in `codex` profile and
selectable as `hooks = "codex"` in the config file, adds
`-c 'notify=["<octo>","hook","agent-turn-complete"]'`. `OCTO_AGENT_HOOKS` turns it off.

**Payload.** Codex passes JSON as the last argument. `octo hook` uses that argument if
it is a JSON object, and reads stdin otherwise. The conversation id is `session_id` or
`thread-id`.

**Title turns.** Codex also notifies for the request that names a conversation, under a
`thread-id` that can't be resumed, possibly before the real turn. A payload with a
`thread-id` is sent only if a file ending `-<thread-id>.jsonl` exists under
`${CODEX_HOME:-~/.codex}/sessions`.

**State.** A hook event normally turns the output heuristics off for good
([ADR 0003](0003-agent-state.md)), but Codex has no event for the start of a turn. In a
Codex pane, input after a turn-end report drops the hook state, and output from before
that input, so the heuristics apply until the next report. A pane counts as Codex if it
runs `codex`, or if its profile has `hooks = "codex"` and no custom command. This needs
no protocol change. A `HookEvent` variant for "turn ended" would, and a fixed flag on
every pane would weaken the hooks of agents that report turn starts.

**Resume.** `resume <id>` follows the hook arguments. Whether a custom command already
picks a conversation now depends on the hooks kind (`profile::picks_own_session`),
since `-c` means `--continue` to Claude and a config override to Codex.

No protocol change.

## Consequences

- While Codex works, its state is as good as the heuristics: a turn that stays quiet
  shows as waiting, and can be sent a queued prompt ([ADR 0046](0046-queued-prompts.md)).
- Permission prompts, todos and sub-agents are not reported, so a queued prompt can be
  typed into an approval dialog.
- A user's own `notify` is hidden while in octo.
- `-c` is marked deprecated in codex-cli 0.177.4 and may be removed.
- If Codex changes where it saves conversations, every event is dropped and the pane
  falls back to the heuristics.

## Deviations from the plan

- The title-turn filter was added after the real payloads were captured.
- The plan expected output heuristics to still show working at the start of a turn.
  A hook event had turned them off, so the **State** rule above was added.
- The test payload is rebuilt from the recorded keys; the capture was not kept.
- The end-to-end check drove the CLI against a fake model server, not the TUI.
