Status: done 2026-12-12
# Push a worktree and open a pull request
**Goal:** prefix `P` on a worktree pane asks for a title, pushes the branch and opens a GitHub PR.
The pane stays open and shows `#N`; `P` again pushes new commits to the same PR.
**ADR:** amends [0006](../../decisions/0006-review-and-merge.md); 0027 is written in the last task.

## Decisions
- Use the `gh` CLI: it owns auth and GitHub Enterprise, and octo needs no HTTP or token code.
- Title prompt prefilled with the pane name; the body lists the branch's commit subjects. Ready for review, not draft.
- First commit what is uncommitted (message `<name> (<branch>)`, as `m` does). Refuse while `Working` or exited, like `u`.
- Network work never runs in `handle()`: it would stall the client and a tokio worker. It gets a plain
  `std::thread`, not `spawn_blocking`, which would hold up daemon shutdown.
- `merging` is held only for the local step, not the push. A per-pane flag refuses a second `P` meanwhile.
- Never force-push. A rejected push is an error with git's message.
- The remote branch name can differ: slugs like `octo/claude` repeat, and merged branches linger on the remote.
  Take the first of `<branch>`, `<branch>-2`, … that is absent, or whose commit is an ancestor of ours (a retry).
- Order for a new PR: push, look for an open PR on that branch (adopt it), else create. So a retry after `gh` fails works.
- With a known PR, check it is still open before pushing. If not, forget it and say to press `P` again.
- The PR is saved as an optional `SavedPane` field, so the manifest `VERSION` stays 2.

## Assumptions
- ⚠ Remote: `branch.<base>.remote`, else `origin`. It must be the repo the PR targets; fork workflows are out of scope.
- ⚠ `m` and `X` still work with an open PR and leave it open on GitHub; their dialogs say so.
- Out of scope: CI/review/merged tracking, cleanup after merge, editing the body, drafts, `octo pr` on the CLI.

## Touches
- `crates/octo-core/src/pr.rs` (new), `crates/octo-core/src/{lib,worktree,engine,manifest}.rs`
- `crates/octo-protocol/src/{lib,messages}.rs`, `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs`
- `crates/octo-tui/src/{app,view}.rs`; `PaneInfo` fixtures in `octo-server/src/notify.rs` and `octo/src/main.rs`

## Risks
- `git add --all` now publishes: an untracked, unignored secret would reach GitHub. The prompt says it commits everything.
- Local base commits that were never pushed become part of the PR. The notice counts them.
- The daemon keeps the environment it started with, so `SSH_AUTH_SOCK` or `GH_TOKEN` may be missing or stale.
- A pre-push hook can be slow, hence the 5 min push timeout. Killing git can leave its children holding
  pipes, so output goes to temp files rather than pipes.
