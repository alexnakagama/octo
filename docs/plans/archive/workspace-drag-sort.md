Status: done 2026-12-22

# Drag to sort workspaces
**Goal:** Drag a name left or right in the workspace bar to set its place; the daemon keeps it.   **ADR:** new 0087 (task 6); amends 0014, 0015. Pattern: [ADR 0086](../../decisions/0086-sidebar-drag-sort.md)

## Decisions
- `WorkspaceInfo.order: u32`, starting as the workspace's id — new ones land last without a counter.
- `ClientMsg::MoveWorkspace { workspace, to }`: takes the place of `to`, those between shift by one; the existing `order` values are handed out again — same rule as `MovePane`.
- `Engine::workspaces()` and `App.workspaces` are sorted by `(order, id)` — bar numbers, `1`-`9`, `(`/`)`, navigator, palette, overview, phone view and `octo workspace ls` all follow without further changes.
- No manifest change: `saved()` lists workspaces in order, and a restore numbers them as listed.
- Bar only (user's choice); navigator rows are not draggable.
- Pressing another workspace still switches at once (user's choice), so the dragged one is always the current one.
- Pressing the current one opens its menu on **release**, and only if the pointer never left its entry (user's choice). Right-click still opens it on press.
- While dragging, `◂`/`▸` in the accent color marks the entry whose place it would take; no live reorder (user's choice).

## Assumptions
- Releasing off the bar, or on the workspace's own entry after leaving it, cancels.
- No keyboard equivalent. Entries that don't fit in the bar can't be drop targets.
- ⚠ A spawn that names no workspace goes to the first in the user's order, not the lowest id: a restore renumbers in that order, so the default would otherwise change on restart.

## Touches
- `octo-protocol`: `messages.rs`, `lib.rs` · `octo-core`: `engine.rs` · `octo-server`: `connection.rs`, `tests/attach.rs`
- `octo-tui`: `app.rs`, `view.rs`, `status.rs` (test literal) · `octo`: `main.rs` (test literal)
- docs: `README.md`, `docs/architecture.md`, ADR 0087

## Risks
- Workspace ids follow the new order after a daemon restart, so a script holding a numeric id can hit another workspace. Restores already renumber today, but only to close gaps.
- One move sends several `WorkspaceUpdated`; a client may draw a half-applied order for a frame.
