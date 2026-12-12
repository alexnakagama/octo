# ADR 0039: Warn when worktrees change the same files

Status: Accepted
Date: 2026-12-12

Builds on [ADR 0006](0006-review-and-merge.md) (worktree review) and
[ADR 0025](0025-update-from-base.md) (updating from the base branch).

## Context

Agents in separate worktrees can't see each other. That two of them were editing the
same file showed up only as a conflict, once one branch had been merged.

## Decision

**Paths are compared, not hunks.** It is cheap enough for the 2 s pass. The paths come
from the `git diff` and `ls-files` that already measure a worktree's changes, now read
with `-z`, so no git process is added and names arrive unquoted. Committed,
uncommitted and untracked files count, and a rename counts as both its old and new
path.

**Who is compared.** Worktrees of the same repository with the same base branch,
whatever their agents are doing: finished, unmerged work still collides. A pane whose
pull request is merged is left out, as is one without a base branch.

**On the wire**, `PaneInfo.overlaps` lists per peer its pane id, the shared paths (at
most 200) and their total count (`PROTOCOL_VERSION` 15). Ids rather than names, so a
rename never leaves a stale one. `PaneInfo` is resent on every activity change, hence
the cap. It is computed after every pane has been measured, and sent only when it
differs.

**Lockfiles are ignored by default**, since nearly every branch that adds a dependency
rewrites them. `overlap_ignore` in the config replaces the list, and `[]` ignores
nothing. An entry without `/` matches a file name anywhere; with one, it is a path
from the repository's root and everything below it. No globs, so no new dependency.

**Quiet by design.** Only marks in the theme's warning color: `⚠N` in the sidebar (N
distinct files), a line on the overview card naming the peer with the most shared
files, and `⚠` in the diff's file panel. No notification, no place in the attention
queue, and merging isn't blocked. `octo ls --json` has the field; the table doesn't.

## Deviations from the plan

None.

## Consequences

- A warning doesn't mean a conflict: two agents may have changed different parts of a
  file. Predicting real conflicts (`git merge-tree`) is left for later.
- Work outside a worktree, such as in your own checkout, isn't compared.
- A mark can be one pass (about 2 s) out of date, also after a peer closes.
- The overlap line takes the card's last preview row. Short cards and a card being
  replied to don't show it.
- In a narrow sidebar the change stats and `↓N` win over `⚠N`, which wins over the
  pull request number.
- The diff's file panel misses paths past the cap, and a renamed file that a peer
  knows by its old name.
- `overlap_ignore` is read when the daemon starts.
