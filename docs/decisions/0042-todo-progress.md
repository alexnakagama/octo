# ADR 0042: Todo progress (how far an agent is through its list)

Status: Accepted
Date: 2026-12-13

## Context

The activity line says what an agent is touching right now, not how much of the work is
left. Claude Code keeps a todo list, and its tool calls go through the hooks octo already
installs. Builds on [0016](0016-activity-detail.md) (activity detail).

Payloads captured from Claude Code 2.1.346 (`crates/octo/tests/fixtures/todo/`) show two
tool families:

- `TodoWrite` sends the whole list on each call:
  `tool_input.todos[] { content, status, activeForm }`.
- `TaskCreate` and `TaskUpdate` send one change per call. `TaskCreate` has `subject` and
  `activeForm` in `tool_input`, but the new id only in `tool_response.task.id`, which
  has no `activeForm`. `TaskUpdate` has `tool_input { taskId, status?, subject?,
  activeForm? }`, and `status` can be `deleted`.

## Decision

- **Both families are supported.** Since the Task tools send changes, the list lives in
  the engine, not in the one-shot `octo hook` process.
- **Parsed on `PostToolUse`:** the tool has succeeded, and the `TaskCreate` id exists.
  `TodoWrite` → `Replace` (ids are positions), `TaskCreate` → `Add`, `TaskUpdate` →
  `Update`, or `Remove` for `deleted`. An item's text is its `activeForm`, else its
  `content` or `subject`. An unknown status counts as pending.
- **Wire types:** `ClientMsg::Hook { todo: Option<TodoOp> }` carries the change.
  `PaneInfo.todos: Option<TodoProgress { done, total, current }>` carries only a
  summary, so `PaneUpdated` stays small; clients just draw a bar. `current` is the first
  item in progress. `PROTOCOL_VERSION` 15 → 16.
- **Engine:** `Engine::todo(pane, op)`, separate from `hook`. The connection calls it
  after `hook`, so a report that starts a new conversation clears the old list first. It
  keeps at most 100 items of 80 chars, ignores unknown ids and sends `PaneUpdated` only
  when the summary changes.
- **Lifetime:** unlike activity, a state change keeps the list. It is cleared when the
  agent's session id changes (`/clear`, a new conversation), by an empty `TodoWrite`, or
  when the pane exits. A finished list stays as `✓ 5/5`. It isn't saved in the manifest.
- **Subagents** share the session's Task list, so their Task calls count. A `TodoWrite`
  with an `agent_id` is ignored, so a subagent's own list can't replace the main one.
- **Shown in:** overview cards (`▰▰▰▱▱ 3/5 · Writing tests`, on its own row above the
  detail), tile headers (the count, before the activity), the status bar (focused pane,
  Normal mode) and a `TODO` column in `octo ls` (`3/5`, `✓5/5`, `-`; `--json` has the
  field). The sidebar shows it too (see the sidebar amendment below). The drawing is one
  pure module, `octo-tui/src/todo.rs`.

## Consequences

- A daemon restart loses the list. The resumed conversation's `TaskUpdate`s name ids the
  engine no longer has, so they are ignored; only tasks created afterwards are counted.
  A `TodoWrite` restores the whole list.
- A change whose hook never arrives leaves the count wrong for the same reason.
- Codex and agents without hooks show no progress.
- The `agent_id` field of subagent payloads is not covered by the captured fixtures.
- Item texts are written by the agent and are visible to every attached client and in
  `octo ls --json`.

## Deviations from the plan

In a narrow tile header the plan had the count dropped first. It is added whenever it
fits whole after the state, and the activity gets what is left, so the activity is cut
first.

## Amendment (2026-12-14): octo turns the todo tools on

The context above assumed Claude Code offers a todo tool. By default, 2.1.346 offers
none with Sonnet, Opus or Haiku 5.5, so there was nothing to report and no progress
showed. With `CLAUDE_CODE_ENABLE_TODO_TOOLS=1`, Sonnet 5.5 gets the Task tools.

`hook_args` now sets that variable in the `env` of the `--settings` it passes to Claude.
It comes with the hooks, so it reaches exactly the sessions that can report progress.
The cost: those sessions carry extra tools, and a `"0"` in the user's or project
settings doesn't turn them off. Panes with a custom command are left alone and need the
variable set by hand. The variable is not part of a documented interface that octo
relies on elsewhere; if Claude Code drops it, progress depends on its defaults again.


## Amendment (2026-12-14): sidebar

The wide sidebar shows the progress of an unfinished list (`▰▱▱ 2/5`) at the start of
each agent's second line, in both sidebar orders, so agents can be compared without
opening the overview. There is no protocol change.

- The bar has 3 cells and the current item is left out, since the activity on the same
  line already says it.
- The progress takes its room first and the status text is cut to what is left. When
  space is short the bar is dropped before the count.
- A finished list is not shown, or every idle agent would keep a `✓ 5/5`. Cards and the
  status line still show it.
- The slim rail, tree rows and one-line entries are unchanged, so a list too long for
  two-line entries shows no progress there.

In a narrow sidebar (about 20 to 24 columns) little of the status text remains.
