# ADR 0044: Sub-agent tree (what an agent has delegated)

Status: Accepted
Date: 2026-12-13

## Context

A Claude Code agent can start sub-agents with its `Agent`/`Task` tool, and octo showed
only the parent. Builds on [0016](0016-activity-detail.md) (activity detail),
[0032](0032-grouped-sidebar.md) and [0033](0033-slim-sidebar.md) (sidebar rows), and
reuses the pipeline of [0042](0042-todo-progress.md) (todo progress).

Sub-agents can run in the background (checked on Claude Code 2.1.346), so the end of
the tool call, or of the parent's turn, isn't the end of the sub-agent.

## Decision

- **Tracked through hooks.** `octo hook` turns each payload into an op:
  - `PreToolUse` → `Start { id: tool_use_id, kind: subagent_type, text: description }`.
  - `PostToolUse` with `tool_response.status == "async_launched"` →
    `Rename { id, to: agentId }`; otherwise `Stop { id }`.
  - `SubagentStop` → `Stop { id: agent_id }`. It is now among the injected hooks.
  - `Stop` → `Retain { ids }`, the running `subagent` entries of `background_tasks`
    (none if the field is missing). This removes entries left by interrupts or lost
    events.
  - `UserPromptSubmit` changes nothing: a finished background agent's notification
    arrives as a prompt.
- **Calls made inside a sub-agent** (payloads with `agent_id`) are ignored, so nested
  sub-agents aren't listed.
- **Wire:** `ClientMsg::Hook { subagent: Option<SubagentOp> }`, and
  `PaneInfo.subagents: Vec<Subagent { id, kind, text, since }>`, oldest first.
  `Hook.event` became `Option<HookEvent>`: `SubagentStop` sends `None`, so it changes
  neither the pane's state nor its activity. `PROTOCOL_VERSION` 17 → 18.
- **Engine:** `Engine::subagent(pane, op)`, called after `hook` and `todo`. It keeps at
  most 16 entries of 80-char texts, ignores unknown ids and sends `PaneUpdated` only on
  a change. The list is cleared by a new agent session and by pane exit, and isn't saved
  in the manifest.
- **Activity:** `PreToolUse` for `Agent`/`Task` reads `Agent: <description>`.
- **Sidebar:** the layout is chosen as before, then `├`/`└` tree rows are inserted only
  if *all* parents' trees fit in the rows left over. Otherwise each parent shows `⑂N`.
  A tree has at most 3 rows and then `└ +N more`; clicking it selects the parent.
  `sidebar_rows` stays the one source for drawing and clicks.
- **Elsewhere:** the tile header, overview card and overview list show `⑂N` before the
  activity, and `octo ls --json` has the field. The rail and the `octo ls` table don't
  change. The drawing is one pure module, `octo-tui/src/subagents.rs`.

## Consequences

- A finished sub-agent resumed with a follow-up message isn't listed again.
- A daemon restart loses the list.
- Manual hook setups must add `SubagentStop`, or a background sub-agent stays listed
  until the parent's next `Stop`.
- The hook tests use hand-written payloads; no captured `Agent` or `SubagentStop`
  payloads are committed as fixtures.
- Codex and agents without hooks show no sub-agents.
- Descriptions are written by the agent and are visible to every attached client and in
  `octo ls --json`.

## Deviations from the plan

The plan added the tree rows inside `list_rows`/`grouped_rows`. They are inserted
afterwards by `with_trees` in `sidebar_rows`, which covers both sidebar orders.
