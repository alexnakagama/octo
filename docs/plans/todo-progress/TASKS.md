# Tasks: todo progress
Status: not started

- [ ] 1. Capture real hook payloads (manual, no code)
  - edit: `crates/octo/tests/fixtures/todo/{todowrite,taskcreate,taskupdate,taskupdate_deleted}.json` (new)
  - how: in a scratch project, add a PostToolUse hook `tee -a /tmp/claude-1000/payloads.jsonl`, ask Claude for a 3-step todo list, then copy one payload of each kind. Check the assumptions in PLAN.md and update it if they're wrong.
  - done: 4 fixture files parse with `jq . crates/octo/tests/fixtures/todo/*.json`

- [ ] 2. Add the wire types and bump the protocol
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` | read: `messages.rs:93-107`, `messages.rs:274-304`, `messages.rs:408-415`, `lib.rs:16`
  - contract: `TodoStatus`, `TodoItem`, `TodoOp`, `TodoProgress` as in PLAN.md, deriving the same traits as `Activity`; `PaneInfo.todos: Option<TodoProgress>`; `ClientMsg::Hook.todo: Option<TodoOp>`; `PROTOCOL_VERSION = 16`; fix the literal at `messages.rs:629`
  - done: `cargo test -p octo-protocol`

- [ ] 3. Add `todos: None` / `todo: None` to every literal (mechanical, after: 2)
  - edit: `octo-core/src/engine.rs:620`, `octo-server/src/notify.rs:192,261`, `octo-tui/src/status.rs:501`, `octo-tui/src/app.rs` (6 sites), `octo-tui/src/view.rs:2808,2856,4453`, `octo/src/main.rs:786`, Hook literals `octo-server/tests/attach.rs:206,249,658`, `octo/src/hook.rs:158`, destructure `octo-server/src/connection.rs:155`
  - find: `grep -rn "PaneInfo {\|ClientMsg::Hook {" --include=*.rs crates`
  - done: `cargo build --all-targets`

--- session cut: protocol -> core ---

- [ ] 4. Keep the list in the engine
  - edit: `crates/octo-core/src/pane.rs`, `crates/octo-core/src/engine.rs` | read: `pane.rs:28-68`, `engine.rs:1098-1130`, test pattern `engine.rs:1915-1960`
  - contract: `PaneState.todos: Vec<TodoItem>`; `fn progress(items: &[TodoItem]) -> Option<TodoProgress>` (None when empty); `pub fn todo(&self, pane: PaneId, op: TodoOp) -> Result<(), CoreError>` applies the op under the pane lock, caps 100 items and the text length, ignores unknown ids, publishes `PaneUpdated` only when `info.todos` changes. `hook` clears todos when `agent_session` changes. `refresh` leaves them alone.
  - done: `cargo test -p octo-core todo`

- [ ] 5. Route `todo` through the connection (after: 4)
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` | read: `connection.rs:150-165`, `attach.rs:200-260`
  - contract: on `Hook { todo: Some(op), .. }`, call `engine.todo(pane, op)` after `engine.hook`; an error becomes the same reply `hook` gives
  - done: `cargo test -p octo-server --test attach todo`

- [ ] 6. Parse the todo tools in `octo hook`
  - edit: `crates/octo/src/hook.rs` | read: `hook.rs:50-119`, `hook.rs:140-168`, tests `hook.rs:188-215`
  - contract: `fn todo_op(event: &str, payload: Option<&str>) -> Option<TodoOp>`, used only for `posttooluse`; mapping as in PLAN.md; an unknown status is `Pending`; `run` sends it in `Hook.todo`. Tests `include_str!` the task 1 fixtures.
  - done: `cargo test -p octo todo_op`

--- session cut: engine -> ui ---

- [ ] 7. Pure renderer
  - edit: `crates/octo-tui/src/todo.rs` (new), `crates/octo-tui/src/lib.rs` | read: `crates/octo-tui/src/age.rs` (pattern for a small pure module)
  - contract: `pub fn bar(p: &TodoProgress, cells: usize) -> String` (`▰▰▰▱▱`); `pub fn count(p: &TodoProgress) -> String` (`3/5`, or `✓ 5/5` when done == total); `pub fn spans(p, room: usize, theme: &Theme) -> Vec<Span<'static>>` (bar + count + `· current`, drops parts that don't fit: current first, then bar)
  - done: `cargo test -p octo-tui todo::`

- [ ] 8. Cards and tile headers
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1360-1430` (header activity), `view.rs:2468-2562` (card detail), tests `view.rs:3597-3680`
  - contract: card: the progress line above the activity/last-line detail when `info.todos` is Some. Header: a compact `count` before the ` · activity` part; drop it first when there isn't room.
  - done: `cargo test -p octo-tui todo`

- [ ] 9. Status bar segment
  - edit: `crates/octo-tui/src/status.rs` | read: `status.rs:34-68`, `status.rs:139-157`, tests `status.rs:487-520`
  - contract: `context()` adds a `todo::spans` segment for the focused pane; it's the first to go when `room` is short
  - done: `cargo test -p octo-tui status`

- [ ] 10. `octo ls` column
  - edit: `crates/octo/src/main.rs` | read: `main.rs:560-600`
  - contract: header `TODO` (`{:<5}`) after `DOING`; `ls_row` shows `count` without the space (`3/5`, `✓5/5`) or `-`
  - done: `cargo test -p octo ls_row`

## Fresh session
- [ ] 11. Docs: `docs/agents.md` (todo tools and PostToolUse), `docs/architecture.md` (ADR link), `docs/decisions/0042-todo-progress.md` from `git diff` + PLAN.md, including the fixture findings
  - done: Verify from CLAUDE.md passes
