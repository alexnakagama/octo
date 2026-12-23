Status: done 2026-12-23
# Board view
**Goal:** Prefix `B` opens a full-screen board: agents of all workspaces as cards under Working, Needs you, Ready to review, PR open and Merged. Cards move by themselves.   **ADR:** to write, `docs/decisions/0091-board-view.md`
## Decisions
- TUI only, no protocol, daemon or config change: every column derives from `PaneInfo`.
- Pure model in a new `board.rs`, as `files.rs` does for the file view; drawing stays in `view.rs`.
- Column rules, first match wins (`None` = not on the board):
  1. `is_shell` -> `None`
  2. `Starting`/`Working` -> Working, unless Starting with PR trouble (`needs_attention()`) -> Needs you
  3. `Waiting` whose activity isn't `TurnDone` -> Needs you (question, permission, unknown)
  4. `pr_status.state == Merged` -> Merged
  5. PR trouble (`pr_status.trouble()`), any state left, exited included -> Needs you
  6. `pr` set and not `Closed` -> PR open (status not fetched yet counts as open)
  7. `branch` set and `changes.files > 0` -> Ready to review (finished turn, idle or exited; closed PR too)
  8. `Waiting` -> Needs you (finished turn, nothing to review)
  9. otherwise -> `None`, counted in the footer as idle or exited
- A finished turn is `Waiting` + `TurnDone`, so rule 3 must precede 7 and exclude it, or Ready to review stays nearly empty.
- Cards settle like sidebar groups: into Needs you at once, elsewhere after `GROUP_HOLD_MS`.
- The mode stores the selected `PaneId`, not an index, so a card keeps its selection when it moves.
- Order in a column: oldest `state_since` first, then id.
- `v` `m` `P` `f` focus the agent, leave the board and call `run_command`; its flows need focus and Normal mode. If the agent lacks a worktree (`v m P`) or PR (`f`), flash and stay.
- Below 24 cells per column (120 wide) or 8 rows: one list with column headings. `h`/`l` move by column there too, so `App` needs no layout input.
## Assumptions
- Locally squash-merged agents vanish from the board, because `merge` removes the pane.
- ⚠ An agent sharing the checkout (no worktree) never reaches Ready to review: `changes` is only measured for worktrees.
- Cards show no live screen and take no replies; the overview does both.
- The five columns are always drawn, empty ones included. Workspace name on a card only with 2+ workspaces.
## Touches
- `crates/octo-tui/src/board.rs` (new)
- `crates/octo-tui/src/{lib,app,commands,view,status,help}.rs` (modify)
- `README.md`, `docs/architecture.md` (modify), `docs/decisions/0091-board-view.md` (new)
## Risks
- Agents without hooks have no `TurnDone`, so theirs sit in Needs you while Waiting, even with changes to review.
- `Mode` is `Copy` and matched exhaustively in places: the new variant must land with its draw, status and `fades_background` arms (task 2).
