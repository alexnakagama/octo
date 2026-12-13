Status: done 2026-12-13
# Todo progress
**Goal:** Show each agent's todo-list progress (`▰▰▰▱▱ 3/5 · Writing tests`) on overview cards, tile headers, the status bar and `octo ls`, built from Claude Code's todo tool calls.
**ADR:** builds on `docs/decisions/0016-activity-detail.md`; write `0042-todo-progress.md` at the end.

## Decisions
- Support both tool families: `TodoWrite` (whole list each call) and `TaskCreate`/`TaskUpdate` (one change per call; Claude Code 2.1 uses these). Because the Task tools send one change at a time, the list lives in the **engine**, not in the one-shot `octo hook` process.
- Wire: `TodoStatus { Pending, InProgress, Completed }`, `TodoItem { id: String, text: String, status }`, `TodoOp { Replace(Vec<TodoItem>), Add(TodoItem), Update { id, status: Option<TodoStatus>, text: Option<String> }, Remove { id } }`. Field `ClientMsg::Hook.todo: Option<TodoOp>`. Summary `TodoProgress { done: u16, total: u16, current: Option<String> }` in `PaneInfo.todos: Option<TodoProgress>`. `PROTOCOL_VERSION` 15 → 16.
- Only the summary goes on the wire, not the items. Clients only draw a bar, so this keeps `PaneUpdated` small.
- Parse on **PostToolUse**: the tool has succeeded by then, and `TaskCreate`'s id only exists in `tool_response`. `TodoWrite` → `Replace` (ids = index). `TaskCreate` → `Add`. `TaskUpdate` → `Update`, or `Remove` when status is `deleted`.
- `text` = `activeForm` if there is one, else `content`/`subject`. `current` = text of the first `InProgress` item.
- New `Engine::todo(pane, op)` instead of a sixth `hook` parameter: no churn in the 17 `hook` test calls. The connection calls it after `hook` when `todo` is `Some`.
- Lifetime: `refresh` does **not** clear todos (unlike activity). They clear when the agent's session id changes (`/clear`, new conversation), on `Replace(vec![])`, or when the pane exits. When everything is done the UI shows `✓ 5/5` until the next list. Not persisted in the manifest.
- Caps: 100 items, item text cut to `MAX_ACTIVITY_CHARS`. Ops for unknown ids are ignored.
- Rendering lives in one pure module `octo-tui/src/todo.rs`, shared by the card, the header and the status bar. Not shown in the slim sidebar.
- `octo ls`: a `TODO` column (`3/5`, `✓5/5`, `-`), 5 chars wide, after `DOING`. `--json` picks up the new field automatically.

## Assumptions
- Payload shapes (confirmed on Claude Code 2.1.346, fixtures in `crates/octo/tests/fixtures/todo/`): `TodoWrite.tool_input.todos[] {content,status,activeForm}`; `TaskCreate.tool_input {subject,description,activeForm}` with the id in `tool_response.task.id` (`activeForm` is only in `tool_input`); `TaskUpdate.tool_input {taskId,status?,subject?,activeForm?}`.
- The PostToolUse hook has no matcher (docs/agents.md:135), so it fires for these tools.
- Codex and agents without hooks show no progress.

## Touches
- `crates/octo-protocol/src/{messages.rs,lib.rs}`, `crates/octo-core/src/{engine.rs,pane.rs}`, `crates/octo-server/src/{connection.rs,notify.rs}`, `crates/octo-server/tests/attach.rs`
- `crates/octo/src/{hook.rs,main.rs}`, `crates/octo/tests/fixtures/todo/*.json` (new)
- `crates/octo-tui/src/{todo.rs (new),lib.rs,view.rs,status.rs,app.rs}`
- `docs/agents.md`, `docs/architecture.md`, `docs/decisions/0042-todo-progress.md` (new)

## Risks
- Subagents share the session's Task list (same `session_id`, ids continue), so their Task calls belong in it. Their payloads carry `agent_id`; ignore `TodoWrite` when it's set, so a subagent's own list can't replace the main one.
- 15 `PaneInfo {` literals in 7 files need `todos: None` (task 3).
