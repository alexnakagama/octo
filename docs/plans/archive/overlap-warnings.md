Status: done 2026-12-12

# Overlap warnings
**Goal:** Show when agents in separate worktrees are changing the same files, before one of them is merged.   **ADR:** builds on [0006](../../decisions/0006-review-and-merge.md) and [0025](../../decisions/0025-update-from-base.md); new 0039 in the last task

## Decisions
- Compare file paths, not hunks — cheap enough for the 2 s pass. `git merge-tree` is a later feature.
- Paths come from the `git diff` and `ls-files` that `diff_stat` already runs, switched to `-z` — no extra git processes, and names arrive unquoted.
- A rename counts as touching both its old and its new path.
- Peers are panes with the same `Worktree.repo` and the same `Some(base_branch)`, in any agent state: finished, unmerged work still collides. A pane whose PR is merged is left out.
- `PaneInfo.overlaps` carries peer ids, not names — the UI looks names up, so a rename never leaves a stale one.
- Overlaps are computed in a second step of `refresh_changes`, after every pane is measured — `measure` only sees one pane.
- `overlap_ignore` replaces the default lockfile list; `[]` ignores nothing. No globs, so no new dependency.
- Quiet by design: `theme.warn` marks only. No notification, no attention-queue entry, merge isn't blocked.

## Assumptions
- ⚠ Lockfiles are ignored by default: `Cargo.lock`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, `bun.lock`, `uv.lock`, `poetry.lock`, `Gemfile.lock`, `composer.lock`, `go.sum`.
- ⚠ On the card, the overlap takes the last preview row instead of replacing the activity text.
- `octo ls --json` gets the field through serde; the `octo ls` table doesn't change.
- A marker can be up to one pass (about 2 s) out of date, also after a peer closes.

## Touches
- `crates/octo-protocol/src/{lib,messages}.rs`, `crates/octo-core/src/{worktree,pane,engine,lib}.rs` (modify), `crates/octo-core/src/overlap.rs` (new)
- `crates/octo-server/src/lib.rs`, `crates/octo/src/{config,main}.rs`, `crates/octo-tui/src/view.rs` (modify)
- `PaneInfo` literals in tests: `octo-server/src/notify.rs`, `octo-tui/src/{status,app,view}.rs`, `octo/src/main.rs`; `ServerConfig` literals: `octo-server/tests/attach.rs`

## Risks
- `PaneInfo` is resent on every activity change, so a repo-wide reformat could make it large. Hence the 200-path cap per peer, with `total` holding the real count; the diff panel can miss marks past the cap.
- `--numstat -z` writes a rename as `added\tremoved\t\0old\0new\0`. Parsing it as one record per NUL would break the existing counts.
- Protocol 15 refuses a daemon still running 14, as with earlier bumps.
