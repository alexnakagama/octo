Status: done 2026-12-12

# Update a worktree from its base branch
**Goal:** prefix `u` merges the base branch into the focused agent's worktree. Conflicts stay
in the worktree, and octo offers to send them to the agent. The main checkout changes only on `m`.
**ADR:** amends [0006](../../decisions/0006-review-and-merge.md); 0025 is written in the last task.

## Decisions
- Merge, not rebase: `m` squashes anyway, and conflicts are resolved once.
- The local base branch only: no fetch. Manual only: octo never updates a worktree by itself.
- `Worktree.base` stays immutable and saved as is (no manifest bump). The baseline is computed on
  each use by `current_base`, so it is also right when the agent merges the base itself.
- During a conflicted update the baseline is `MERGE_HEAD` (checked with git: otherwise the base
  branch's own changes show up as the agent's).
- `Engine::update` refuses while the pane is `Working`, has exited, or has unresolved conflicts.
  It commits uncommitted work first, as `m` does.
- A conflict is a normal outcome, not an error: it has its own `ServerMsg`, and
  `PaneInfo.base.conflicts` keeps the files so `u` can offer the hand-off again.
- `m` hitting a conflict still restores the main checkout, then the TUI offers the update.
- The hand-off reuses the review paste path (bracketed paste, delayed Enter, same refusals) and
  always asks `y` first.

## Assumptions
- ⚠ Octo can't tell whether the agent resolved a conflict well. Committed leftover markers are
  only caught by reading the diff.
- No abort key: `git merge --abort` in the worktree, or ask the agent.
- Shell panes get the file list as a flash, not a prompt.
- No CLI command, and `octo ls` doesn't show the behind count.

## Touches
- `crates/octo-core/src/{worktree,engine}.rs`, `crates/octo-protocol/src/{messages,lib}.rs`
- `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs`
- `crates/octo-tui/src/{app,view,review}.rs`; `PaneInfo` test fixtures in `notify.rs` and `main.rs`

## Risks
- `squash_merge` runs `git add --all`, which marks conflicts as resolved and would commit the
  markers. The unmerged check must come before it.
- The 2 s measuring pass gains a few git processes per worktree. Keep `--no-optional-locks`.
- `Working` is a guess for agents without hooks, so an update can still land mid-edit.
