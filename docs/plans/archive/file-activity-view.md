Status: done 2026-12-18
# File activity view
**Goal:** a full-screen TUI overlay that lists the files agents are changing right now, grouped by file: which agents edited each one, how long ago, and whether two agents are on the same file. Enter jumps to the agent.   **ADR:** builds on 0016 (activity), 0039 (overlaps), 0026/0045 (overlays)

## Decisions
- Two sources, merged in the TUI: **touches** (Claude `Edit|Write|MultiEdit|NotebookEdit` PreToolUse hook paths, with a time) and **changed files** (git, already measured per worktree for overlaps, `engine.rs:1393` `measure` → `st.changed_files`).
- The hook sends a structured `file: Option<String>` beside `activity`, instead of parsing the `"Edit <path>"` text back out of the activity.
- Engine normalizes paths: relative to the pane's worktree, else to `info.cwd`, else kept absolute. That way git paths and hook paths match.
- New `PaneInfo` fields: `touched: Vec<FileTouch>` (newest first, deduped, max 50) and `changed_files: Vec<String>` (sorted, max 200, same cap as `overlap::MAX_FILES`). Each is published only when it changes.
- The TUI groups rows by `(workspace, path)`, so the same relative path in two projects doesn't merge. A file is "shared" when 2+ panes appear on its row.
- Row order: newest touch first, then files that only git reports, alphabetically. Touches older than 30 min are dropped unless git still reports the file.
- Opened with prefix `F` ("Files", free), plus a palette entry. Mode `Files { selected }`, copied from Overview.
- TUI only: no CLI or phone view in v1.

## Assumptions
- Restart-exited-agent lands first, so `PROTOCOL_VERSION` goes 28 → 29. If not, bump whatever is current.
- ⚠ Codex has no Edit/Write tool (it uses `apply_patch`), so its files show only from git, and only with a worktree. Parsing apply_patch is out of scope.
- Touches live in memory: lost on daemon restart, cleared by a pane restart. That's fine for "right now".
- Panes without a worktree have no git list, only touches.
- `Read` is not a touch.

## Touches
- `crates/octo-protocol/src/{messages.rs,lib.rs}` (modify); every `PaneInfo { .. }` / `ClientMsg::Hook { .. }` literal (mechanical: notify.rs, push.rs, main.rs, status.rs, view.rs, app.rs, attach.rs, hook.rs, pane.rs, engine.rs)
- `crates/octo/src/hook.rs` (modify)
- `crates/octo-core/src/touch.rs` (new), `engine.rs`, `lib.rs` (modify)
- `crates/octo-server/src/connection.rs`, `tests/attach.rs` (modify)
- `crates/octo-tui/src/files.rs` (new), `app.rs`, `view.rs`, `commands.rs`, `lib.rs` (modify)

## Risks
- `PaneUpdated` now fires on every edit, carrying up to 50 touches and 200 paths. That's fine at hook rates, but don't publish when nothing changed (only the time of an already-first path changing still counts as a change, because the age is shown).
- Path normalization on macOS (`/private/var` vs `/var`) can stop a worktree prefix from stripping. Canonicalize both sides, and fall back to the raw path.
