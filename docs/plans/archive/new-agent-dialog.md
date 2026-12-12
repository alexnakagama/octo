Status: done 2026-12-12

# New agent dialog
**Goal:** `Ctrl-B c`, the welcome screen and the split picker's "new …" rows open one form: task, agent, name, worktree. The agent starts already working on the task.   **ADR:** 0034 (written last); amends 0005, 0018, 0023

## Decisions
- `Mode` is `Copy`, so `Mode::Spawn` becomes a unit variant and the form lives in `App.spawn: Option<SpawnForm>`, as `reply` and `diff` do.
- Form state is pure and in a new `spawn.rs`; drawing stays in `view.rs`.
- Enter starts from any field. Ctrl-J, Alt-Enter and Shift-Enter add a line to the task; Ctrl-J is the hinted one because every terminal sends it.
- Tab/Shift-Tab and ↑/↓ change field, ←/→ change the agent, Space toggles the worktree. `j`/`k`/`w`/`q`/`1`–`9` now type into the task, so `Ctrl-B c`, Enter still starts the first agent.
- Ctrl-N starts the agent and keeps the form open with an empty task and name, for handing out several tasks. Ctrl-Enter isn't distinguishable in many terminals.
- The name is suggested from the task until edited. With no task, `name` is `None` and the server uses the profile name, as today.
- The worktree toggle starts at the last choice sent, off at first; kept in `App`, lost on detach (user's choice).
- "new …" in the split picker opens the form with that agent chosen; the picker loses its own `w` toggle (user's choice).
- The welcome screen draws the same form under the logo, without a popup border (user's choice).
- A failed start brings the form back, so a typed task isn't lost (e.g. worktree on outside a git repo).

## Assumptions
- ⚠ Text is edited at the end only (type, paste, Backspace), like every other octo input. No cursor movement in the task.
- Esc drops the form and its text.
- The task is not saved anywhere, as ADR 0010 says.
- Mouse clicks in the form stay ignored (ADR 0014).
- Reusing the multi-line box for review comments and replies is a separate change.

## Touches
- `crates/octo-tui/src/spawn.rs` (new), `app.rs`, `view.rs`, `lib.rs` (modify)
- `docs/decisions/0034-new-agent-dialog.md` (new), ADRs 0005/0018/0023, `docs/architecture.md`, `docs/agents.md`
- No protocol, daemon or dependency change

## Risks
- `claude -- <prompt>` and `codex -- <prompt>` were never checked against the real agents (ADR 0010). Task 1 does it first; if one fails, fix `profile::prompt_args` in `octo-core` before the UI.
- Shell and config profiles get the task typed raw, so each line break may act as Enter. The TUI doesn't know a profile's prompt mode; document it, don't block it.
- `ServerMsg::Error` doesn't say which request failed. A late error from something else (e.g. a PR) while a start is in flight can reopen the form although the agent starts.
