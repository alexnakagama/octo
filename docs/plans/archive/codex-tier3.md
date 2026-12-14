Status: done 2026-12-14
# Codex support tier 3: todo progress and sub-agents
**Goal:** hooked `codex` panes show todo progress and a sub-agent list, as `claude` panes
do, if Codex 0.177.4's hooks report them. A sub-agent's own hooks must never drive its
parent pane.
**ADR:** extends [0042](../../decisions/0042-todo-progress.md), [0044](../../decisions/0044-subagent-tree.md), [0048](../../decisions/0048-codex-approvals.md); new 0049.

## Decisions
- Reuse the wire types as they are: `TodoOp::Replace` for a plan, `SubagentOp` for agents.
  Mapping lives in `octo hook` (hook.rs), so no protocol change, no `PROTOCOL_VERSION` bump.
- Two independent gates, set by task 1: **todos** (tasks 3) and **sub-agents** (tasks 4–5).
  A closed gate ships nothing for that half; record which and why in ADR 0049.
- Task 2 (sub-agent hooks don't reach the parent's state) ships whenever task 1 sees a
  sub-agent's hooks reach octo at all, gates or not: it's a bug in tier 2, not a feature.
- Sub-agents without a hook signal are not tracked: no screen scraping for them.
- Decided with the user during task 2: a sub-agent's `PermissionRequest` marks the parent
  pane waiting; its other hooks don't touch the pane's state. Known cost: after approval the
  pane can read waiting until the parent's next hook, and a queued prompt may be sent then.
- Codex `Stop` sends no `Retain` (no task list). So an agent stopped by v2 `interrupt_agent`
  stays listed until the conversation changes.

## Assumptions (checked in task 1: Codex 0.177.4, fake model, `--dangerously-bypass-hook-trust`)
Payloads are in `crates/octo/tests/fixtures/codex/`.

**Todo gate: open.** `update_plan` fires `PreToolUse`/`PostToolUse` with
`tool_name: "update_plan"`, `tool_input: {explanation, plan: [{step, status}]}` and
`tool_response: "Plan updated"`, called directly or from code mode (`functions.exec`).
Caveat: none of the models tried (fallback `gpt-5-codex`, `gpt-5.5`, `gpt-6-sol`,
`gpt-6.1-sol`, `gpt-6.2-sol`) offers the tool by default; it needs
`tools.update_plan.enabled=true`. octo doesn't set that (not decided).

**Sub-agent gate: open.** `SubagentStart`/`SubagentStop` fire in both multi-agent
versions, with `agent_id` and `agent_type`, under the parent's `session_id`.
- v1 (`multi_agent_v1`): `tool_name` is `spawn_agent` (no prefix), then
  `multi_agent_v1wait_agent`, `...close_agent`, `...resume_agent`, `...send_input`.
  `spawn_agent` response: `{agent_id, nickname}`.
- v2 (`collaboration`, what the gpt-6.x catalog models use): `collaborationspawn_agent`,
  `...wait_agent`, `...followup_task`, `...interrupt_agent`. Agents are addressed by
  `task_name`; `agent_id` appears only in the sub-agent's own events. No `close_agent`.
  The real API marks `message` as encrypted: don't rely on it for a label.
- An agent left running after the parent's `Stop` sends `SubagentStop` when it ends.
- **Stopping a running agent sends no `SubagentStop`** (v1 `close_agent`, v2
  `interrupt_agent`, both `previous_status: "running"`). v1's `tool_input.target` is the
  `agent_id`; v2's is the task name, which can't be matched to an `agent_id`.
- `followup_task` / `resume_agent` + `send_input` send a second `SubagentStop` but no
  second `SubagentStart`.

**A sub-agent's own hooks reach the parent's hook command** (same env, same
`session_id`), marked by `agent_id`: `PreToolUse`, `PostToolUse`, `PermissionRequest`,
and in v1 `UserPromptSubmit`. It sends no `SessionStart` or `Stop`. So the earlier worry
(another `session_id` clearing the lists) was wrong, but child events do drive the
parent's state, activity and todos.

### Where this contradicts the tasks (decide before tasks 2-5)
- Task 2: a child's `PermissionRequest` opens an approval dialog in the parent's TUI, so
  dropping every child event would lose "waiting for you". The parent's `Stop` can arrive
  while the dialog is open.
- Task 2: `SubagentStart`/`SubagentStop` carry `agent_id` too and must still give their
  `subagent` op. A child's todo op must be dropped.
- Task 5: Codex's `Stop` has no `background_tasks`, so today's `"stop"` arm in
  `subagent_op` would send `Retain { ids: [] }` and drop agents left running. Skip
  `Retain` for Codex payloads.

## Touches
- `crates/octo/src/hook.rs` (modify), `crates/octo/tests/fixtures/codex/*.json` (new)
- Conditional: `crates/octo-core/src/profile.rs` (modify)
- `docs/agents.md`, `docs/decisions/0049-codex-todos-subagents.md` (new)

## Risks
- Both gates may close. Then tier 3 is task 1, possibly task 2, and the ADR.
- Adding `SubagentStart`/`SubagentStop` to `CODEX_EVENTS` changes the hook args and their
  trust hashes. A wrong hash opens every hooked pane on `Hooks need review` (now guarded,
  but still a broken start). Test the hash against what Codex computes, as tier 2 did.
- Payloads come from one Codex version with a fake model; renames break silently
  (no todos or sub-agents shown, nothing worse).
