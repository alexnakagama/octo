Status: done 2026-12-11
# Git worktree per agent
**Goal:** Opt-in per spawn: create a git worktree + branch for the agent and run it there, so parallel agents on one repo don't clash. Clean up on close if nothing would be lost.
**ADR:** none yet (task 9 writes `docs/decisions/0005-worktree-per-agent.md`)

## Decisions
- Location `<repo>/.octo/worktrees/<slug>`, branch `octo/<slug>`; `.octo/` is appended once to `.git/info/exclude` (via `git rev-parse --git-common-dir`) so it never shows in `git status`.
- `<slug>` = pane name; if the path or branch already exists, append `-2`, `-3`, … (pane ids restart per daemon, so they can't be used for uniqueness).
- Base = `HEAD` of the repo containing `req.cwd`, recorded as a commit id at creation.
- Git logic lives in a new `octo-core/src/worktree.rs` and shells out to `git` (`std::process::Command`), with no git crate. The core stays free of sockets and UI, and it can be tested with temporary repos.
- Opt-in: `SpawnRequest.worktree: bool`; the agent runs in the worktree, and `PaneInfo.cwd` = the worktree path plus a new `PaneInfo.branch: Option<String>` for the sidebar.
- On close: kill the process, then `git worktree remove` (without `--force`: git itself refuses a worktree with modified or untracked files). If that worked and `rev-list base..branch` is empty, `git branch -D`. Otherwise keep it and report it.
- Close reports through a new `ServerMsg::Notice { message }` (TUI → flash). `Engine::close` returns the notice text.
- Protocol change breaks compatibility → `PROTOCOL_VERSION` 1 → 2.

## Assumptions
- `git` is on the daemon's PATH. If cwd isn't a git repo and worktree mode was requested, spawn fails with `CoreError::Worktree(msg)` (shown as a flash).
- Running `git worktree add` synchronously inside `Engine::spawn` is fast enough (spawn is already synchronous).
- ⚠ `kill-server` and daemon shutdown leave worktrees alone. Only an explicit pane close cleans up. Panes whose process exited still get cleaned up when they're closed.
- ⚠ Spawning from inside an existing octo worktree nests under *that* worktree's toplevel. This is acceptable for v1.

## Touches
- `crates/octo-protocol/src/{messages.rs,lib.rs}` (modify)
- `crates/octo-core/src/worktree.rs` (new), `engine.rs`, `pane.rs`, `lib.rs`, `Cargo.toml` (modify)
- `crates/octo-server/src/connection.rs` (modify)
- `crates/octo-tui/src/{app.rs,view.rs}`, `crates/octo/src/main.rs` (modify)
- `docs/architecture.md`, `docs/decisions/0005-worktree-per-agent.md`

## Risks
- Tests need a real `git` binary. Set `user.name`/`user.email` with `-c` in test helpers so CI without a git config works.
- The agent process can still hold files open in the worktree when it's removed. On Linux that's harmless; macOS untested.
- Clippy `unwrap_used`/`expect_used` also apply to tests: use `?` with `-> Result<…>` test signatures.
