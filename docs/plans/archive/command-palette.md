Status: done 2026-12-12
# Command palette
**Goal:** Prefix `:` opens a centered box; typing filters agents, workspaces and commands, and Enter goes to or runs the selected one.   **ADR:** 0031 (written in task 7)

## Decisions
- One `Command` enum and one `GROUPS` table feed the prefix keys, the prefix menu and the palette. Today the keys (`on_key_prefix`) and labels (`key_groups`) are separate and can drift.
- Own matcher, no dependency: every whitespace-separated term must be a case-insensitive subsequence of one field (name, workspace, branch or command title).
- Empty query: agents in `overview_order()` with the focused one last, then workspaces, then commands. So prefix `:` Enter goes to the most urgent other agent.
- With a query, rows sort by score inside each group, and groups sort by their best score (ties: agents, workspaces, commands). Otherwise a weak agent match would beat the exact command `zoom`.
- The selection is a `PaletteRow`, not an index, so rows that move while agents change state don't change the target. Any edit of the query selects the first row.
- If the selected row is gone, Enter selects the first row and runs nothing. It must never act on a row the user didn't choose.
- Commands run through the same `run_command` as the keys, so existing confirmations stay. Exception: "Close agent" asks first (`Pending::ClosePane`), though prefix `x` doesn't, since a wrong row is easier to hit.
- The box has a fixed size, so it doesn't jump while typing.
- `Ctrl-B g` stays as it is.

## Assumptions
- Only arrows, Ctrl-N/Ctrl-P and the wheel move the selection; `j`/`k`/`q` are text.
- Review commands show only if the focused pane has a worktree, as in the prefix menu.
- Out of scope: hover selection, marking matched letters, recent commands, theme names as rows, starting an agent from a typed task.

## Touches
- `crates/octo-tui/src/commands.rs` (new), `crates/octo-tui/src/palette.rs` (new)
- `crates/octo-tui/src/{app,view,lib}.rs` (modify)
- `docs/agents.md`, `docs/architecture.md` (modify), `docs/decisions/0031-command-palette.md` (new)

No protocol, config or dependency change.

## Risks
- Task 2 moves every prefix command. Behavior must not change: existing `prefix` tests pass unedited.
- Arrow keys depend on `split_count()`, and digits carry an index. Both stay in `on_key_prefix`, outside `Command`.
- `App.input` is shared with prompts and replies: clear it when the palette opens and before running a row, since rename and PR prompts fill it.
- `hit` and the drawing must use the same area, line and scroll helpers, or clicks land on the wrong row.
