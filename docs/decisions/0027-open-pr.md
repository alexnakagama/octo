# ADR 0027: Push a worktree and open a pull request

Status: Accepted
Date: 2026-12-12
Amends: [ADR 0006](0006-review-and-merge.md)
Amended by: [ADR 0028](0028-pr-tracking.md) (the PR is followed after it is opened)

## Context

The only way out for an agent's work was `m`, a squash merge into the local base
branch. Projects that review on GitHub had to leave octo to push the branch and open
the pull request by hand.

## Options considered

- Call the GitHub API: octo would need an HTTP client and to handle tokens and
  GitHub Enterprise. Rejected.
- Use the `gh` CLI (chosen): it already owns all of that. It's an optional
  dependency, needed only for this.

## Decision

**Key.** The prefix key followed by `P` on a worktree pane asks for a title,
prefilled with the pane name, pushes the branch and opens a PR that is ready for
review, listing the branch's commit subjects. The pane stays open. `P` again pushes
new commits to the same PR without asking.

**Local step.** Uncommitted work, untracked files included, is committed first, as `m`
does. It's refused while the pane is working or has exited, if the worktree started on
a detached `HEAD` or left its branch, with a merge or unresolved conflicts in it,
without the remote, or with nothing to propose. The remote is `branch.<base>.remote`,
else `origin`, and must be the repository the PR targets.

**Branch name.** Slugs such as `octo/claude` repeat, and merged branches linger on the
remote. The name used is the first of `<branch>`, `<branch>-2`, … that the remote
lacks, or has at a commit the worktree already contains (a retry). Never force-push:
a rejected push is an error with git's message.

**Retry.** A new PR is pushed, then an open PR on that branch is adopted, else one is
created, so pressing `P` again after `gh` fails works. A known PR is checked to be
open before pushing; if it isn't, it's forgotten and nothing is pushed.

**Not blocking.** `Engine::open_pr` runs on a plain thread: `handle()` would stall the
client and a tokio worker, and `spawn_blocking` would hold up shutdown. The lock that
serializes merges and updates covers only the local step. A second `P` on a pane is
refused while the first runs. git and `gh` can't prompt, are killed after 5 min
(push) or 60 s (the rest), and write to temporary files, not pipes, which the
children of a killed process would hold open.

**State.** `PaneInfo.pr` (number, URL, remote branch) is saved as an optional field of
the saved-panes file, whose version doesn't change. The sidebar and overview card show
`#N`, and the merge and discard dialogs say that the PR stays open.

**Protocol.** `PaneInfo.pr` and `ClientMsg::OpenPr` are incompatible changes, so
`PROTOCOL_VERSION` is 13. The reply is `Notice` or `Error`; an attached client gets
it after the replies to later requests.

## Consequences

- Gains: an agent's work goes to GitHub review without leaving octo.
- `git add --all` now publishes: an untracked file that isn't ignored, secrets
  included, reaches GitHub.
- Base commits that were never pushed become part of the PR. The notice counts them.
- The daemon keeps the environment it started with, so `SSH_AUTH_SOCK` or `GH_TOKEN`
  may be missing or stale.
- An adopted PR is reported as `pushed to PR #N`, and keeps its own title.
- `m` and `X` work as before, even during a push, which they don't stop. The PR and
  the remote branch stay.
- octo doesn't follow the PR: a merged or closed one is noticed only on the next `P`.
- No fork workflows, drafts, body editing or CLI command.
