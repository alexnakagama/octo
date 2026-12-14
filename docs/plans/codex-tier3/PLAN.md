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

## Assumptions (from the tier-2 probe; ⚠ = to check in task 1)
- The tier-2 probe kit still works: `codex` 0.177.4 under
  `/tmp/claude-1000/s/150353816863/scratchpad/npm`, fake model server `srv/fake.py`,
  logging hook `srv/hook.sh`. If it's gone, reinstall `@openai/codex@0.177.4` in this
  session's scratchpad.
- ⚠ Todos: the default tool list offered no `update_plan` (seen: `exec_command`, `goals`,
  `multi_agent_v1`, …), though the binary holds the name 22 times. It may need a feature
  flag or model family. `goals` is a single objective, not a todo list: not used.
- ⚠ Sub-agents: `multi_agent_v1` has `spawn_agent`, `send_input`, `wait_agent`,
  `close_agent`, `resume_agent`. Hooks were only seen with `tool_name: "Bash"`; unknown
  whether these calls fire `PreToolUse`/`PostToolUse`, or `SubagentStart`/`SubagentStop`.
- ⚠ A spawned agent is its own Codex thread. If it inherits the `-c hooks` and
  `OCTO_PANE`, its `UserPromptSubmit`/`Stop` carry another `session_id`, which
  `Engine::hook` (engine.rs:1150-1170) takes as a new conversation: state flips and the
  todo and sub-agent lists are cleared.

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
