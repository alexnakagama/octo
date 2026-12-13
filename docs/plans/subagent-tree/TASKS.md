# Tasks: sub-agent tree
Status: not started

- [ ] 1. Add the wire types and bump the protocol
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs:16`
    | read: `messages.rs:270-350` (TodoOp/TodoProgress/PaneInfo), `messages.rs:454-464`
  - contract: `pub struct Subagent { pub id: String, pub kind: String, pub text: String, pub since: u64 }`;
    `pub enum SubagentOp { Start { id: String, kind: String, text: String }, Stop { id: String }, Clear }`;
    `PaneInfo.subagents: Vec<Subagent>` (after `todos`); `ClientMsg::Hook.subagent: Option<SubagentOp>`; `PROTOCOL_VERSION = 18`.
    Fix every `PaneInfo {..}`/`Hook {..}` literal so the workspace builds (`engine.rs:624`, test literals, `connection.rs:155`, `hook.rs` run).
  - done: `cargo build --all-targets`

- [ ] 2. Build `SubagentOp` in `octo hook`
  - edit: `crates/octo/src/hook.rs` | read: `hook.rs:76-173` (`activity`, `todo_op`), `hook.rs:211-240`
  - contract: `fn subagent_op(event: &str, payload: Option<&str>) -> Option<SubagentOp>`:
    for tool `Task`|`Agent` without `agent_id`, PreToolUse → Start{id: tool_use_id, kind: subagent_type or "agent", text: clip(description)} and PostToolUse → Stop{id};
    UserPromptSubmit|Stop → Clear. A missing `tool_use_id` returns None. `activity`: Task/Agent → `Agent: <description>`.
  - done: `cargo test -p octo hook`

- [ ] 3. Store sub-agents in the engine and route the op in the server
  - edit: `crates/octo-core/src/engine.rs`, `crates/octo-core/src/pane.rs`, `crates/octo-server/src/connection.rs:155-165`
    | read: `engine.rs:1105-1155` (`hook`, `todo`), `engine.rs:1390-1420` (`apply_todo`), `pane.rs:40-62`, `pane.rs:248-258`
  - contract: `pub fn subagent(&self, pane: PaneId, op: SubagentOp) -> Result<(), CoreError>`. Writes `st.info.subagents` directly
    (no shadow list); `MAX_SUBAGENTS = 16`, a Start beyond the cap is ignored, a Start with a known id replaces that entry, Stop with an unknown id is a no-op;
    sends `PaneUpdated` only on change. Cleared in `hook` on a new session (next to `todos`, `engine.rs:1117-1121`) and on exit (`pane.rs:253`).
    The server calls it after `todo`, in the same `and_then` chain.
  - done: `cargo test -p octo-core subagent` (new tests: start/stop/clear publish, cap, cleared on new session and on exit)

- [ ] 4. Add a server round-trip test
  - edit: `crates/octo-server/tests/attach.rs` | read: `attach.rs:239-280` (`hook_todo_updates_attached_clients`)
  - contract: a Hook with `subagent: Start` reaches an attached client as `PaneUpdated` with one sub-agent.
  - done: `cargo test -p octo-server subagent`

--- session cut: core -> tui ---

- [ ] 5. Add the `subagents` render helpers
  - edit: `crates/octo-tui/src/subagents.rs` (new), `crates/octo-tui/src/lib.rs:23` | read: `crates/octo-tui/src/todo.rs:1-60`
  - contract: `pub fn badge(n: usize) -> Option<String>` (`"⑂N"`, None for 0);
    `pub fn tree_lines(subs: &[Subagent], max: usize, width: u16, frame: usize, theme: &Theme) -> Vec<Line<'static>>`:
    `├`/`└`, working spinner, `kind · text`, cut to width, `└ +N more` past `max`.
  - done: `cargo test -p octo-tui subagents`

- [ ] 6. Show the count in the pane header, overview card and overview list
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1415-1445` (header todo + activity), `view.rs:2548-2575` (card detail), `view.rs:2404-2488`
  - contract: `⑂N` in the `working` color, placed after the todo count and before the activity. The text yields first when the width is short.
  - done: `cargo test -p octo-tui header && cargo test -p octo-tui overview`

- [ ] 7. Add tree rows to the sidebar, with a badge fallback
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:919-1046` (density, `SidebarRow`, `sidebar_rows`, `list_rows`, `grouped_*`), `view.rs:1127-1270` (badges, entries)
  - contract: new `SidebarRow::Subagents(PaneId)` holding a parent's tree block. It is added in `list_rows`/`grouped_rows` only if every
    block fits in the rows left after the chosen density; otherwise `sidebar_badges` shows `⑂N`. Clicking a tree row selects the parent.
  - done: `cargo test -p octo-tui sidebar` (new: tree shown when roomy, badge when crowded, click on tree selects parent)

## Fresh session
- [ ] 8. Document it in `docs/agents.md` (Activity detail table at 26-59, and a new "Sub-agents" section after Todo progress at 60-72)
  and write `docs/decisions/0044-subagent-tree.md` from `git diff` + `PLAN.md`.
  - done: the ADR records the shipped behavior and any deviations; run Verify (`cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`)
