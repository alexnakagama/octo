Status: done 2026-12-11
# Review and merge agent worktrees
**Goal:** See what each worktree agent changed (sidebar stats and a diff view) and squash-merge or discard its work from the TUI.
**ADR:** builds on `docs/decisions/0005-worktree-per-agent.md`; new ADR 0006 records merge/discard.

## Decisions
- **Squash merge** of `octo/<slug>` into the base branch, as one commit made in the repo's main checkout. Agents leave many WIP commits.
- **Uncommitted work is committed first** in the worktree (`git add -A` + commit), so the merge includes everything the agent changed.
- **Refuse rather than guess:** the merge fails with a notice, and nothing changes, if the main checkout isn't on the base branch, has local changes, the base was a detached HEAD, or there's nothing to merge. On a conflict, run `git reset --merge` and refuse.
- **Base branch recorded at spawn** (`symbolic-ref --short -q HEAD`) as `Worktree.base_branch: Option<String>`. Today only the base commit is stored.
- **Diff scope:** `git diff <base>` in the worktree (committed + uncommitted tracked changes). Untracked files are listed by name and counted in `files`. Their lines aren't counted.
- **After a merge:** kill the pane, remove the worktree (never `--force`), delete the branch with `-D`, since its content is now on the base branch.
- **Discard:** kill, `worktree remove --force`, `branch -D`. This is the only `--force` in octo, and it comes after an explicit y/n confirmation in the TUI.
- **Stats refresh:** every 2 s from the daemon, through `spawn_blocking`, outside every pane lock. A `PaneUpdated` is sent only when the stat changes. The 4 Hz tick is left as it is.
- **Diff transfer:** request and reply (`ClientMsg::Diff` → `ServerMsg::Diff`), capped at 4 MiB with a `truncated` flag (frame limit is 16 MiB).
- New messages and the `PaneInfo.changes` field are incompatible, so → `PROTOCOL_VERSION = 3`.

## Assumptions
- ⚠ The commit in the worktree and the squash commit use the user's git identity. If none is configured, the merge fails with git's message. octo doesn't set one.
- ⚠ Merging while the agent is still Working is allowed (the confirmation prompt warns). Files the agent writes after the commit keep the worktree on disk, with a notice.
- Squash commit message: `<pane name> (octo/<slug>)`. The user can amend it.
- Adopting worktrees left over from an earlier daemon is out of scope (separate feature).

## Touches
- `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` (modify)
- `crates/octo-core/src/worktree.rs`, `crates/octo-core/src/engine.rs`, `crates/octo-core/src/pane.rs` (modify)
- `crates/octo-server/src/connection.rs`, `crates/octo-server/src/lib.rs`, `crates/octo-server/tests/attach.rs` (modify)
- `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` (modify)

## Risks
- `git` runs synchronously in the connection task for merge, discard and diff, the same way `close` runs it today. On a big repository this can stall that one client.
- A squash conflict leaves the index conflicted until `reset --merge`. If the reset fails too, the main checkout needs manual repair. Report git's stderr verbatim.
- The sidebar is narrow, so the stats may need to drop to `+N` only (or be hidden) below some width.
