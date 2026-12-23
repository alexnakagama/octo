# ADR 0094: Pinned agents in the sidebar

Status: Accepted
Date: 2026-12-23

Builds on [ADR 0032](0032-grouped-sidebar.md) (grouped sidebar) and
[0086](0086-sidebar-drag-sort.md) (manual order). It amends both: pinned panes come
before the others in either sidebar order.

## Context

Where an agent or shell sat in the sidebar followed its state (grouped list) or its
place in the manual order (flat list). There was no way to keep one at the top.

## Decision

- **A pin belongs to the pane**, not the client: `PaneInfo.pinned`, set by
  `ClientMsg::PinPane { pane, pinned }`. It sets a value instead of toggling, so two
  clients can't undo each other; an unchanged value sends no event.
  `PROTOCOL_VERSION` goes from 36 to 37.
- **Saved as `SavedPane.pinned`** in the manifest, so it survives a pane restart and a
  daemon restart. Manifests without it load as unpinned.
- **Pinned panes come first in their workspace**, then the manual order. The flat list,
  the rail and next/previous all follow.
- **Grouped sidebar:** a PINNED heading above NEEDS YOU, in the accent color. A waiting
  pinned pane stays there and its glyph shows the state. Under PINNED the manual order
  applies, not how long each has waited. Rows are as tall as in the group their state
  would put them in.
- **Flat list:** `⚑` in the accent color takes the place of the space after the number,
  so widths don't change.
- **A rail too short for every pane** still counts by state, so a waiting pinned pane
  shows in the counts.
- **Toggled** with prefix `*`, "Pin or unpin agent" in the command palette, or the
  pane's right-click menu (Rename / Pin or Unpin / Close; `p` picks it). The workspace
  menu is unchanged.
- **Dragging** works between two pinned or two unpinned panes. A drop across that line
  is ignored, since the move would not show.

## Consequences

- Clients older than this are refused: a running daemon must be restarted after
  upgrading.
- "Oldest waiting" (prefix `a`) ignores pins.
- The overview, board, phone view and navigator keep their own order.
- There is no CLI command or config key for pins.
