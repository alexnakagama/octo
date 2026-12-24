# ADR 0006: Review and merge agent worktrees

Status: Accepted
Date: 2026-12-11
Amends: [ADR 0005](0005-worktree-per-agent.md)
Amended by: [ADR 0024](0024-review-comments.md) (untracked files appear in the diff
with their contents; comments on it), [ADR 0025](0025-update-from-base.md) (update
from the base branch; what stats, diff and merge compare with),
[ADR 0027](0027-open-pr.md) (push and open a pull request)

## Context

[ADR 0005](0005-worktree-per-agent.md) leaves an agent's work on an `octo/<slug>`
branch. Seeing what it changed, and bringing it back or throwing it away, still meant
leaving octo and running git by hand.

## Options considered

### A. Leave it to git
No code and nothing can go wrong in octo, but every agent costs the same handful of
commands, including finding its worktree.

### B. A merge commit or rebase that keeps the agent's commits
Keeps the full history, but that history is mostly work-in-progress commits, and
uncommitted work needs a commit anyway.

### C. Review in the TUI, squash merge or discard (chosen)
One commit per agent on the base branch. octo refuses whenever the result isn't
obvious, and leaves those cases to git.

## Decision

**Option C.** The git logic is in `octo-core/src/worktree.rs`. In the TUI, on a pane
with a worktree, the prefix key followed by `v` shows the diff, `m` merges and `X`
discards. Merge and discard ask for a `y` first.

**Stats and diff.**
- Both compare the worktree with the commit its branch started at, so they cover
  committed and uncommitted changes. Untracked files are counted and listed by name;
  their lines aren't counted, and neither are binary files'.
- The daemon re-measures every worktree in use each 2 s, and a quiet one each 30 s, on a
  blocking thread, with no pane lock held, and sends `PaneUpdated` only when the numbers change. The sidebar shows
  `+I −D`, or nothing if it doesn't fit.
- The diff is fetched on request, not kept up to date, and cut at 4 MiB with a
  `truncated` flag.

**Merge.** The base branch is the one checked out in the main checkout at spawn time.
Merging:
1. Commits anything uncommitted in the worktree (`git add --all`).
2. Runs `git merge --squash` and commits in the main checkout, with the message
   `<pane name> (octo/<slug>)`.
3. Closes the pane, removes the worktree (without `--force`) and deletes the branch,
   but only if it still points at the commit that was merged.

It's refused, leaving the pane running and the main checkout untouched, if:
- the worktree started on a detached `HEAD`;
- the main checkout isn't on the base branch, has local changes or has a merge in
  progress;
- the worktree is no longer on its own branch;
- there's nothing to merge.

If the squash or its commit fails (a conflict, a hook), `git reset --merge` restores
the main checkout. If that fails too, the error says it needs manual repair. Merges
run one at a time.

Merging while the agent is working is allowed; the prompt says it's working. A commit
made after the merged one keeps the branch, and files left uncommitted keep the
worktree, with a notice.

**Discard** closes the pane, then runs `git worktree remove --force` and
`git branch -D`. It's the only place octo uses `--force`.

**Protocol.** `PaneInfo.changes`, `ClientMsg::{Diff, Merge, Discard}` and
`ServerMsg::Diff` are incompatible changes, so `PROTOCOL_VERSION` is 3.

## Consequences

- Gains: an agent's work can be reviewed and landed without leaving octo.
- The agent's individual commits are lost; the squash commit message is generic, so
  amend it if it matters.
- Both commits use the user's git identity and run their hooks. Without an identity
  the merge fails with git's message.
- A merge that fails after step 1 leaves that commit on the agent's branch.
- Discard closes the pane before deleting, so if git then fails, the worktree stays
  on disk with no pane attached to it.
- `git` runs off the client's connection task, on a blocking thread, one request of a
  client at a time. (At first it ran in the task, and stalled the client.)
- Revisit if: users need to keep the commits or pick the merge target.
