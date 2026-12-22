# ADR 0087: Drag to sort workspaces

Status: Accepted
Date: 2026-12-22

Amends [ADR 0014](0014-mouse-support.md) (a new drag, and when a click opens the
workspace menu) and [ADR 0015](0015-workspaces.md) (the order of the workspaces).
Follows [ADR 0086](0086-sidebar-drag-sort.md).

## Context

Workspaces were listed by id, that is, by creation. There was no way to put the
ones in use next to each other or on the number keys of choice.

## Decision

Dragging a name left or right in the workspace bar sets its place, and **the
daemon keeps it**, so it outlives detaching and a daemon restart.

- **Wire.** `WorkspaceInfo.order: u32` is the workspace's id until it is moved, so
  new workspaces land last without a counter. `ClientMsg::MoveWorkspace {
  workspace, to }` gives `workspace` the place of `to`, and those between shift by
  one. `PROTOCOL_VERSION` is 35.
- **Engine.** A move hands out again the `order` values already held, so they stay
  unique and below any new id. Each workspace that changed gets a
  `WorkspaceUpdated`.
- **Restore.** The manifest is unchanged: workspaces are saved in this order, and a
  restore numbers them as listed.
- **What follows it.** Everything that lists workspaces: the bar numbers,
  `1`-`9`, `(`/`)`, the navigator, the palette, the overview, the phone view and
  `octo workspace ls`.
- **Default workspace.** A spawn that names none goes to the first in this order,
  no longer the lowest id. A restore renumbers in this order, so the default would
  otherwise change on restart.
- **Mouse.** A left press on another workspace still switches to it at once, so
  the dragged one is always the current one. While dragged over another entry, a
  `◂` or `▸` marks the one whose place it would take, in the accent color (in the
  entry's text color if that entry became current mid-drag). Releasing there sends
  the move; releasing anywhere else cancels. There is no live reorder.
- **Menu.** A left click on the current workspace now opens its menu on
  **release**, and only if the pointer never left the entry. Right-click still
  opens it on press.
- **Bar only.** Navigator rows cannot be dragged.

## Consequences

- Workspace ids follow the new order after a daemon restart, so a script holding a
  numeric id can hit another workspace. Restores already renumbered, but only to
  close gaps.
- One move sends several `WorkspaceUpdated`, so a client may draw a half-applied
  order for a frame. Sorting by `(order, id)` keeps it deterministic.
- There is no keyboard equivalent, and entries that don't fit in the bar cannot be
  drop targets.
