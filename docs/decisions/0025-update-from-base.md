# ADR 0025: Update a worktree from its base branch

Status: Accepted
Date: 2026-12-12
Amends: [ADR 0006](0006-review-and-merge.md)

## Context

With several agents on one repository, each merge leaves the other worktrees behind
their base branch. `m` then hits conflicts, restores the main checkout, and the only
way forward was to run git by hand. The diff and stats also compared with the commit
the branch started at, so base commits an agent merged itself showed as its work.

## Options considered

- Rebase the agent's branch: `m` squashes anyway, and a rebase can stop on a conflict
  once per commit. Rejected.
- Merge the base branch into the worktree (chosen): conflicts are resolved once, by
  the agent that wrote the code.
- Update on its own after each merge: it would change files under a running agent.
  Rejected; updating is manual.

## Decision

**Update.** The prefix key followed by `u` merges the local base branch into the
focused pane's worktree. Nothing is fetched, and the main checkout changes only on
`m`. Uncommitted work is committed first, as `m` does, but only if there is something
to merge. It's refused while the pane is working or has exited, if the worktree
started on a detached `HEAD` or left its branch, or with a merge or unresolved
conflicts in it. Updates and merges run one at a time.

**Conflicts** stay in the worktree, markers included. Any other failed merge is
aborted. A conflict is not an error: the daemon answers `UpdateConflict` with the
files. A conflicted `m` still restores the main checkout, answers `MergeConflict`,
and the TUI offers the update.

**Hand-off.** After a `y`, the TUI pastes a prompt naming the files into the agent:
resolve them, keep both sides' intent, run the tests, `git add`, `git commit
--no-edit`, don't abort. It uses the paste path of
[review comments](0024-review-comments.md), with the same refusals. `u` offers it
again while conflicts remain. A shell pane, or a conflict arriving while you are
elsewhere in the UI or focused on another pane, only gets the file names in the
status line.

**Baseline.** Stats, diff, merge and cleanup compare with the merge base of the base
branch and the worktree, computed on each use. While the base branch is being merged,
that is the incoming commit (`MERGE_HEAD`). The commit recorded at spawn is the
fallback when the base branch was rewritten or git can't tell, so the saved-panes
file is unchanged.

**Merge** now refuses a worktree with unmerged files, before `git add --all` could
commit the markers. A resolved merge that wasn't committed is committed by `m`.

**Status.** The 2 s measuring pass also fills `PaneInfo.base` (branch, commits behind,
conflicted files). The sidebar shows `↓N` or `conflict`, dropped before `+I −D` when
space is short.

**Protocol.** `PaneInfo.base`, `ClientMsg::Update` and
`ServerMsg::{UpdateConflict, MergeConflict}` are incompatible changes, so
`PROTOCOL_VERSION` is 12.

## Consequences

- Gains: a conflict can be resolved without leaving octo, and the diff shows only
  the agent's work after a merge from the base.
- octo can't tell whether a conflict was resolved well. Committed leftover markers
  are only caught by reading the diff.
- There is no abort key: run `git merge --abort` in the worktree, or ask the agent.
- `Working` is a guess for agents without hooks, so an update can land mid-edit.
- An agent waiting at a permission prompt can be updated, though the prompt about
  conflicts is not pasted until it is answered.
- The measuring pass runs a few more git processes per worktree.
- No CLI command, and `octo ls` doesn't show how far behind a worktree is.
