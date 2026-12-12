# ADR 0005: Git worktree per agent

Status: amended by [0006](0006-review-and-merge.md) (discarding a worktree uses `--force`) and [0034](0034-new-agent-dialog.md) (the TUI toggle is a form field)
Date: 2026-12-11

## Context

Agents working side by side in one checkout overwrite each other's files and share
one branch and index. Each agent needs its own checkout, without making the user set
it up by hand and without ever throwing away its work.

## Options considered

### A. Leave it to the user
Run `git worktree add` yourself, then start the agent there. No code, but it's
tedious enough that parallel agents end up sharing a checkout, and nothing cleans up.

### B. A worktree for every pane
No flag to remember, but it surprises people who want the agent in their own
checkout, and most panes (a shell, a directory that isn't a repository) don't want one.

### C. Opt-in per spawn (chosen)
`octo new --worktree`, or `w` in the TUI's spawn menu, sets `SpawnRequest.worktree`.
octo creates the worktree and removes it when the pane is closed.

## Decision

**Option C.** The logic is in `octo-core/src/worktree.rs` and runs the `git` binary,
with no git library.

**Creation.**
- The worktree is `<repo>/.octo/worktrees/<slug>` on a new branch `octo/<slug>`,
  starting at the `HEAD` commit of the repository containing the spawn's cwd. That
  commit is recorded as the branch's base.
- `<slug>` is the pane name with everything but ASCII letters, digits and `_`
  replaced by `-` (`agent` if nothing is left). If the directory or the branch
  exists, `-2`, `-3`, … is appended. Pane ids can't be used: they restart with each
  daemon.
- `.octo/` is added once to `info/exclude`, so it doesn't show in `git status` and
  no tracked file changes.
- The pane runs at the worktree's root, even if the spawn's cwd was a subdirectory.
- Outside a repository, or in one without commits, the spawn fails with
  `CoreError::Worktree`. If the process can't be started, the new worktree and
  branch are removed again.

**Cleanup**, only when a pane is closed:
1. Kill the process.
2. `git worktree remove`, never with `--force`, so git refuses if there are modified
   or untracked files. It runs with `status.showUntrackedFiles=normal`, because a
   user config that hides untracked files would let git delete them.
3. If the worktree was removed and the branch has no commits after its base, delete
   the branch.

If anything is kept, `Engine::close` returns a message, the server sends it as
`ServerMsg::Notice` and the TUI flashes it.

**Protocol.** `SpawnRequest.worktree`, `PaneInfo.branch` (shown in the pane header
in place of the cwd) and `ServerMsg::Notice` are incompatible changes, so
`PROTOCOL_VERSION` is 2.

## Consequences

- Gains: parallel agents on one repository don't clash, and their work is ordinary
  branches you can diff and merge.
- `kill-server` and daemon shutdown leave worktrees and branches on disk. A new
  daemon doesn't adopt them; remove them with `git worktree remove`.
- Files ignored by git (build output, a `.env` the agent wrote) don't count as
  changes and are deleted with the worktree.
- Only the `octo/<slug>` branch is checked for new commits. Commits made on a
  detached `HEAD` in the worktree are left unreferenced when it's removed.
- A new worktree has no untracked or ignored files from the main checkout, so
  dependencies and local config have to be set up again.
- Spawning from inside an octo worktree nests the new one under it.
- `git` must be on the daemon's `PATH`, and runs synchronously during spawn and
  close.
- Removing a worktree while a process still holds files in it is harmless on Linux;
  untested on macOS.
- Revisit if: spawn or close become slow on large repositories (move git off the
  request path), or leftover worktrees pile up (add a command to list and prune them).
