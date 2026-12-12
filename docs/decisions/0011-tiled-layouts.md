# ADR 0011: Tiled layouts and per-pane sizing

Status: Superseded by [ADR 0018](0018-manual-splits.md) (the grid and `layout`/`max_tiles`; per-pane sizing stays)
Date: 2026-12-11

## Context

The TUI showed one pane at a time, and `ClientMsg::Resize(Size)` resized every PTY
to that one area. Showing several panes at once needs each PTY to match the size of
its own tile.

## Options considered

### A. Keep one global size and scale tiles on the client
Agents would draw for a size that isn't the one on screen. Rejected.

### B. Manual splits (tmux-style)
Flexible, but needs split state, commands and persistence. Too much for the need.

### C. Automatic grid and per-pane sizes (chosen)

## Decision

**Option C.**

- The grid is a pure function `(area, n) -> Vec<Rect>`: ⌈√n⌉ columns, the last row
  stretched, tiles of at least 20×4 (`grid::fit` shrinks the count if they don't fit).
- Visible set: up to `max_tiles` (default 4) consecutive panes that contain the
  focused one. Zoomed: only the focused pane. `Prefix z` toggles zoom.
- Layout mode is client-only; the manifest and daemon state don't change.
- `ClientMsg::Resize { default: Size, panes: Vec<PaneSize> }`. `default` is the
  full zoomed area, used for new and restored panes. Unlisted panes keep their
  size. The client sends only the sizes that changed. `PROTOCOL_VERSION` 5 → 6.
- The engine resizes each listed pane and emits a `Snapshot` under the pane lock
  ([ADR 0002](0002-screen-sync.md)).
- Config: `layout = "tiled" | "zoomed"`, `max_tiles = 1..=9`.

## Consequences

- With several clients attached, the last resize wins per pane. Clients with
  different layouts will keep resizing shared panes back and forth.
- Toggling zoom or moving focus past the cap resizes panes, so agents redraw.
- Only the focused tile can scroll or show a diff. No mouse focus yet.
