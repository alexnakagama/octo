Status: done 2026-12-13
# Sub-agent tree
**Goal:** When a Claude Code agent starts Task/Agent sub-agents, list them under the parent:
as tree rows in the sidebar when there is room, and as a `⑂N` count elsewhere.
**Builds on:** ADR 0016 (activity), 0021/0032/0033 (sidebar rows), 0042 (todo progress, same pipeline)

## Decisions
- Track sub-agents through the `Agent`/`Task` tool hooks plus `SubagentStop` and `Stop`. Sub-agents can run
  in the background (verified on Claude Code 2.1.346), so `PostToolUse` is not the end of one:
  - `PreToolUse` → `Start {id: tool_use_id}`.
  - `PostToolUse` with `tool_response.status == "async_launched"` → `Rename {id: tool_use_id, to: agentId}`;
    otherwise `Stop {id: tool_use_id}`.
  - `SubagentStop` → `Stop {id: agent_id}`. Newly registered; hand-written hook setups must add it.
  - `Stop` → `Retain {ids}`: the running `subagent` entries of `background_tasks`; none if the field is missing.
    This covers interrupts and lost events.
  - `UserPromptSubmit` → nothing: a finished background agent's notification arrives as a prompt.
- Wire: `SubagentOp { Start { id, kind, text }, Rename { id, to }, Stop { id }, Retain { ids } }` in
  `ClientMsg::Hook.subagent`. `ClientMsg::Hook.event` is `Option<HookEvent>`: `SubagentStop` sends `None`, so
  it changes neither pane state nor activity. `PaneInfo.subagents: Vec<Subagent { id, kind, text, since }>`,
  where the engine sets `since` (ms). `PROTOCOL_VERSION` 17 → 18.
  The list is also cleared on a new agent session and on pane exit, like the todo list.
- Same approach as todo progress: the hook turns the payload into an op, `Engine::subagent` applies it, and
  `PaneUpdated` is sent only when the list changed. Cap of 16 sub-agents; text is cut like activity text.
- Ignore payloads that contain `agent_id`, meaning tool calls made *inside* a sub-agent (same rule as `todo_op`).
- The PreToolUse activity for Task/Agent becomes `Agent: <description>` instead of the bare tool name.
- Sidebar: after the density is chosen (`sidebar_density`/`grouped_height`), tree rows
  (`├ ⠋ Explore · find hook pipeline`, last one `└`) are added only if *all* of them fit in the spare rows.
  Otherwise the parent shows a `⑂N` badge. At most 3 rows per parent, then `└ +N more`. Clicking a tree row selects the parent.
- Pane header, overview card detail, and the overview list show `⑂N` before the activity. New module `subagents.rs`.

## Assumptions
- ⚠ The `PreToolUse`/`PostToolUse` payloads for Task/Agent contain `tool_use_id`, and `tool_input.{description, subagent_type}`.
  Capture a real payload (`OCTO_HOOK_LOG` or `tee`) before task 2.
- ⚠ `⑂` (U+2442) is one column wide in common terminal fonts; fall back to `↳` if not.
- The rail and `octo ls` columns stay unchanged; `octo ls --json` gets the field automatically.
- Codex has no sub-agents in octo's hooks, so nothing changes for it.

## Touches
- `crates/octo-protocol/src/{lib.rs,messages.rs}` (modify)
- `crates/octo/src/hook.rs` (modify)
- `crates/octo-core/src/{engine.rs,pane.rs}`, `crates/octo-server/src/connection.rs` (modify)
- `crates/octo-tui/src/subagents.rs` (new), `view.rs`, `lib.rs` (modify)
- `docs/agents.md`, `docs/decisions/0044-subagent-tree.md`

## Risks
- A finished sub-agent resumed with a follow-up message isn't listed again. Accepted for v1.
- Sidebar row math (densities, grouped heights, hit-testing) is the riskiest part. Keep `sidebar_rows`
  as the single source for both drawing and clicks.
