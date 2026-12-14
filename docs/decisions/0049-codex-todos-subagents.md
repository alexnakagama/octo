# ADR 0049: Codex todo progress and sub-agents

Status: Accepted
Date: 2026-12-14
Extends: [ADR 0042](0042-todo-progress.md) (todo progress),
[ADR 0044](0044-subagent-tree.md) (sub-agent tree),
[ADR 0048](0048-codex-approvals.md) (Codex hooks)

## Context

Hooked `claude` panes show todo progress and a sub-agent list, `codex` panes showed
neither. A Codex sub-agent's own hooks also run the parent's hook command, with the same
environment and `session_id`, so under ADR 0048 they drove the parent pane's state.

## Decision

The mapping lives in `octo hook` and reuses `TodoOp::Replace` and `SubagentOp`, so there
is no protocol change.

**Todo gate: open.** `update_plan` fires `PreToolUse` and `PostToolUse` with the whole
plan, called directly or from code mode. Its `PostToolUse` replaces the todo list. None of
the models tried offers the tool unless `tools.update_plan.enabled` is true, and octo
doesn't set it.

**Sub-agent gate: open.** `SubagentStart` and `SubagentStop` fire in both of Codex's
multi-agent versions, with `agent_id` and `agent_type`. Both events join the injected
hooks, each with its trust hash. `close_agent` also ends a sub-agent, because stopping a
running one sends no `SubagentStop`.

- The label is the agent type alone. v2's spawn message is marked encrypted by the real
  API, and sub-agents are identified from the events, not the spawn call.
- Codex's `Stop` has no task list, so it drops no sub-agents.

**Sub-agents' own hooks.** A Codex payload with `agent_id` comes from a sub-agent and sends
only its sub-agent change: no state, conversation id, activity or todos. The exception is
`PermissionRequest`, which opens a dialog in the parent's TUI, so it marks the pane as
waiting with a permission prompt.

Sub-agents are not looked for on the screen.

## Consequences

- A sub-agent stopped with v2's `interrupt_agent` stays listed until the conversation
  changes or Codex exits: the call names a task, which can't be matched to an `agent_id`.
- A resumed or followed-up sub-agent isn't listed again: it sends a second `SubagentStop`
  but no second `SubagentStart`.
- After a sub-agent's request is approved, the pane can read waiting until the parent's
  next hook, and a queued prompt may be sent then.
- The two new hooks change the injected arguments and trust hashes. A hash Codex rejects
  opens the pane on `Hooks need review`, as in ADR 0048.
- If Codex renames these events or tools, todos or sub-agents stop showing.

## Checked

The payloads were recorded from codex-cli 0.177.4 with a fake model server and
`--dangerously-bypass-hook-trust`; they are the fixtures in
`crates/octo/tests/fixtures/codex/`. The two new trust hashes are tested against values
Codex computed. Not checked: a real model, and sub-agents started by another sub-agent.

## Deviations from the plan

- The plan first dropped every sub-agent hook; `PermissionRequest` is forwarded (decided
  with the user).
- The probe disproved the worry that a sub-agent has its own `session_id` and would clear
  the parent's lists; the problem was its hooks driving the parent's state instead.
- Sub-agents come from `SubagentStart`/`SubagentStop` and `close_agent`, not from the
  `spawn_agent` call.
- Codex's `Stop` sends no `Retain`, unlike Claude Code's.
