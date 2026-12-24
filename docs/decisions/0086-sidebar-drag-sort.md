# ADR 0086: Drag to sort the sidebar

Status: Accepted
Date: 2026-12-22

Amends [ADR 0014](0014-mouse-support.md) (a new drag),
[ADR 0017](0017-agent-rename-and-sidebar-order.md) and [ADR 0033](0033-slim-sidebar.md)
(the order of the flat list).

## Context

The sidebar listed agents by creation or by attention. There was no way to keep
related agents together, or the important one on top.

## Decision

Dragging an agent up or down in the sidebar sets its place, and **the daemon keeps
it**, so it outlives detaching and a daemon restart.

- **Wire.** `PaneInfo.order: u32` is the pane's id until it is moved, so new agents
  land last without a counter. `ClientMsg::MovePane { pane, to }` gives `pane` the
  place of `to`, a pane of the same workspace, and those between shift by one: one
  rule for both directions. `PROTOCOL_VERSION` is 34.
- **Engine.** A move hands out again the `order` values the workspace's panes
  already hold, so they stay unique and below any new id. Each pane that changed
  gets a `PaneUpdated`. A restarted agent keeps its place.
- **Restore.** The manifest is unchanged: panes are saved in this order, and a
  restore numbers them as listed.
- **What follows it.** The sidebar, the slim rail, `n`/`p`, the status index and
  which pane takes focus on a close. `App.panes` stays sorted by id.
- **Mouse.** A left press on an agent still focuses it at once. While dragged over
  another agent, a `▲` or `▼` in the accent color marks the entry whose place it
  would take. Releasing there sends the move; releasing anywhere else cancels.
  There is no live reorder: sub-agent trees make rows uneven, so they would jump
  under the pointer.
- **Only in the "created" order.** The attention order ignores drags. "Created"
  stays the config value and enum name, though the order can now be changed.

## Consequences

- One move sends several `PaneUpdated`, so a client may draw a half-applied order
  for a frame. Sorting by `(order, id)` keeps it deterministic.
- There is no keyboard equivalent, no auto-scroll and no drop on another workspace.
- The overview and the phone view keep their own order.
