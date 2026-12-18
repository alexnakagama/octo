Status: done 2026-12-18
# Restart / resume an exited agent
**Goal:** From the exit card, respawn an exited pane in place: same id, name, workspace, worktree and branch. `r` resumes Claude's conversation (a plain restart for other agents); `R` starts fresh. Also `octo restart <pane> [--fresh]`.
**ADR:** builds on `docs/decisions/0075-exit-summary-card.md`, `0008-session-restore.md`; new ADR 0076 at the end.

## Decisions
- Reuse the restore path: build a `SavedPane` from the live pane (same fields as the manifest save at `engine.rs:520-530`) and run it through `restore` with the old id. No new spawn logic, and resume plus its fallback come for free.
- Same `PaneId`: take the pane out of `inner.panes` **without** `PaneRemoved`, then `start_pane` inserts it under the old id. `panes` is a `BTreeMap` keyed by id, so the sidebar order holds; the TUI `upsert` keeps the entry, layout slot and focus.
- `seq` continues from the old pane's `seq + 1`, so the connection's `seqs` map and `Mirror::apply` (ignores seq ≤ current) don't drop the new output. `PaneAdded` already sends a fresh `Snapshot` (`connection.rs:497-503`), which clears the dimmed screen.
- Only exited panes can be restarted (new `CoreError::NotExited`); a running agent should be closed first.
- Resume fallback: `watch_resume` currently does remove + restore (new id). Give it the pane id to reuse, so a failed resume restarts fresh **in place**.
- Keys: on a focused, exited pane with the card shown, bare `r` / `R` act (the PTY is dead, so keystrokes go nowhere anyway). Prefix `r` is Rename, so no prefix key; the palette gets "Restart agent" (resume).
- Protocol: `ClientMsg::Restart { pane: PaneId, fresh: bool }` → `ServerMsg::Ok`/`Error`. `PROTOCOL_VERSION` 27 → 28.
- `spawned_at` and token usage reset (new run); `pr`, `name` and `workspace` carry over.

## Assumptions
- The new card line `r resume · R fresh · ctrl+b x close` fits `EXIT_CARD_MIN` (24×5); if not, shorten it to `r resume · R new`.
- ⚠ No other code keys on `PaneRemoved` to clean up per-pane state that would go stale (`inner.usage` is cleared by `remove`; the restart path must clear it too). Check `lib.rs:410-440` and `push.rs:246` for anything else.
- Phone view: out of scope.

## Touches
- `crates/octo-protocol/src/{lib.rs,messages.rs}` (modify)
- `crates/octo-core/src/engine.rs` (modify)
- `crates/octo-server/src/connection.rs` (modify)
- `crates/octo-tui/src/{app.rs,view.rs,commands.rs,help.rs}` (modify)
- `crates/octo/src/main.rs` (modify), README.md, `docs/decisions/0076-restart-exited-agent.md` (new)

## Risks
- A pane id reused across a short window: a client could receive `Output` from the old reader thread after the new pane starts. The old reader stops at EOF before the pane is `Exited`, so this should be safe; restart is only allowed on Exited panes.
- The resume watcher thread polls `engine.pane(id)`; with id reuse, a later restart during `RESUME_GRACE` could be misread. Bound it: the watcher checks the `spawned_at` it started with.
