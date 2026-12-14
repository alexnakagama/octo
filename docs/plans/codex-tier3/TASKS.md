# Tasks: Codex tier 3
Status: not started

- [ ] 1. Probe Codex 0.177.4 for plans and sub-agents (no octo code)
  - edit: `crates/octo/tests/fixtures/codex/*.json` (new), `PLAN.md` § Assumptions | read: `/tmp/claude-1000/s/150353816863/scratchpad/srv/{fake.py,hook.sh}`
  - contract: log every hook with all events (incl. `SubagentStart`/`SubagentStop`) while the fake model calls (a) `update_plan`, after finding how to enable it (`codex features list`, binary strings), (b) `spawn_agent` → `wait_agent` → `close_agent`, foreground and left running. Save each distinct payload as a fixture. Record: which events fire for which tool and with what `tool_name`/`tool_input`/`tool_response`; whether the child's own hooks reach the parent's hook command, and with which `session_id`/parent field. Set both gates in `PLAN.md`.
  - done: fixtures saved; `PLAN.md` says **Todo gate: open|closed** and **Sub-agent gate: open|closed**, each with the reason

--- session cut: probe -> code ---

- [ ] 2. Keep a sub-agent's own hooks off its parent pane (only if task 1 saw them arrive)
  - edit: `crates/octo/src/hook.rs` | read: `crates/octo/src/hook.rs:62-70,347-388`, `crates/octo-core/src/engine.rs:1150-1170`
  - contract: in `run`, a Codex payload task 1 identifies as a child thread sends no `event`, `session` or `activity`; only its `subagent` op, if any. Parent payloads unchanged.
  - done: `cargo test -p octo codex`
- [ ] 3. Map Codex plan updates to todos (todo gate)
  - edit: `crates/octo/src/hook.rs` | read: `crates/octo/src/hook.rs:203-249,311-330,630-670`
  - contract: `todo_op("PostToolUse", <update_plan payload>)` → `Some(TodoOp::Replace(..))`; Codex statuses `pending|in_progress|completed` → `TodoStatus`; ids from position. Claude payloads unchanged.
  - done: `cargo test -p octo todo_op`
- [ ] 4. Report Codex sub-agent events (sub-agent gate; only if task 1 needs new events)
  - edit: `crates/octo-core/src/profile.rs` | read: `crates/octo-core/src/profile.rs:22-30,143-174,323-360`
  - contract: `CODEX_EVENTS` gains the events task 1 saw firing, with Codex's default timeout and trust label; hash test extended with a value Codex computed.
  - done: `cargo test -p octo-core profile_codex`
- [ ] 5. Map Codex sub-agent calls to `SubagentOp` (sub-agent gate)
  - edit: `crates/octo/src/hook.rs` | read: `crates/octo/src/hook.rs:25-38,252-308,551-628`
  - contract: `subagent_op` maps the Codex signal task 1 found (`spawn_agent` tool calls or `SubagentStart`/`SubagentStop`) to `Start { id, kind, text }` / `Stop { id }`; id = Codex's agent id; `close_agent` → `Stop`. Claude's `Task`/`Agent` mapping unchanged.
  - done: `cargo test -p octo subagent`

## Fresh session
- [ ] 6. Update the `## Codex` section of `docs/agents.md` and write `docs/decisions/0049-codex-todos-subagents.md` from `git diff` + `PLAN.md`
  - done: records both gates, shipped behavior, and deviations from `PLAN.md`; drops "There is no todo progress or sub-agent list" if no longer true
