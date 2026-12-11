Status: done 2026-12-11
# Session restore
**Goal:** panes survive a daemon restart (crash, reboot, `kill-server`): the daemon saves them to disk, brings them back on startup in their existing worktrees, and Claude panes resume their conversation.   **ADR:** to write as `docs/decisions/0008-session-restore.md` (task 10); builds on 0005/0006.

## Decisions
- Manifest at `$XDG_STATE_HOME/octo/<session>.panes.json` (fallback `~/.local/state/octo/`) — runtime dir is tmpfs and is wiped on reboot.
- JSON via serde_json with a `version` field — readable and fixable by hand; an unknown version is logged and ignored (never deleted).
- Logic lives in `octo-core` (`manifest.rs`, plain files, no sockets); the server owns *when* to load/save.
- Auto-restore at daemon startup, before accepting connections. Pane ids are new; they were never persisted.
- Save on every `PaneAdded`/`PaneRemoved`/`PaneUpdated` that changes saved fields (atomic tmp+rename on a blocking thread); the save task is aborted **before** `engine.shutdown()` so shutdown's removals don't empty the file.
- `kill-server` keeps the manifest; `kill-server --forget` deletes it after the daemon stops.
- Resume: Claude only. `octo hook` reads `session_id` from Claude's stdin JSON payload → `ClientMsg::Hook { session }` → stored on the pane → restart as `claude … --resume <id>`. Codex/shell restart fresh in the same cwd/worktree.
- Worktrees: reattach, never recreate (`git worktree add <path> <branch>` without `-b` if the dir is gone; error if the branch is gone).
- Orphans: octo worktrees (`<repo>/.octo/worktrees/*` in `git worktree list`) under any repo in `Manifest.repos` with no saved pane are restored as `shell` panes, so review/merge/discard work as usual.
- `PaneInfo.restored: bool` → sidebar marker. With `Hook.session`, this bumps `PROTOCOL_VERSION` 3 → 4.

## Assumptions
- ⚠ Claude Code pipes hook JSON with `session_id` on stdin and accepts `--resume <id>` together with `--settings` (verify on the installed version).
- ⚠ Orphan base: `base_branch` = repo's current branch, `base` = `git merge-base <branch> HEAD`; good enough for diff/merge.
- `Manifest.repos` remembers every repo a worktree pane used (pruned when the dir is gone), so orphans are found even after their pane entry is lost.
- A pane that fails to restore is logged and dropped from the manifest (its worktree then shows up as an orphan next time).
- `ServerConfig.state_path: Option<PathBuf>`; `None` disables restore (used by existing tests).

## Touches
- `octo-protocol/src/{messages.rs,lib.rs,paths.rs}` (modify)
- `octo-core/src/manifest.rs` (new), `octo-core/src/{engine.rs,pane.rs,profile.rs,worktree.rs,lib.rs}`, `octo-core/Cargo.toml` (modify)
- `octo-server/src/{lib.rs,connection.rs}`, `octo-server/tests/attach.rs` (modify)
- `octo/src/{main.rs,hook.rs}`, `octo/Cargo.toml` (modify); `octo-tui/src/view.rs` (modify)
- Docs: `docs/decisions/0008-session-restore.md` (new), `docs/architecture.md`, `docs/agents.md`

## Risks
- `octo hook` reading stdin must never block an agent: skip when stdin is a TTY, cap the read (64 KiB) and bound it in time.
- Restoring a pane whose agent fails instantly (e.g. expired `--resume` id) → it exits; the pane shows `exited`. Fallback: if a resumed Claude exits within ~2 s with non-zero status, respawn once without `--resume` (in task 5; drop if too fiddly and note it in the ADR).
- Two daemons for the same session racing on the file — the socket bind already prevents this; save only after a successful bind.
- Restoring dozens of panes at once spawns many agents; acceptable for now.
