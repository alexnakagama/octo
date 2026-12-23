# ADR 0092: Sidebar resize

Status: Accepted
Date: 2026-12-23

Builds on [ADR 0014](0014-mouse-support.md) (mouse), [0020](0020-theme-picker.md)
(writing the config) and [0033](0033-slim-sidebar.md) (rail). It amends one statement
of ADR 0020: `theme` is no longer the only key octo writes.

## Context

The full sidebar was always 30 columns: long agent names were cut on wide terminals, and
the only other choice was the rail.

## Decision

- **Drag the sidebar's right edge** to set its width, from 20 to 80 columns (default 30).
  Panes resize live, as with split dividers.
- **Drawn width** is `min(sidebar_width, columns - 40)`. A small terminal doesn't change
  the saved value, and a press without a drag doesn't either. Under 70 columns there is
  still only the rail, and its edge can't be dragged.
- **Rail.** Dragging to fewer than 14 columns snaps to the rail; 14 to 19 holds at 20.
  The rail's edge drags back out. A drag that ends on the rail saves nothing and keeps
  the width from before it, so `Ctrl-B s` brings that back.
- **Double-click** on the edge (two presses within 400 ms with no drag between) resets
  to 30, opens the full sidebar and saves if the width changed.
- **Saved as `sidebar_width`** in `config.toml`, the way `theme` is. It is written once,
  on release, and only if the width changed. Saving is silent; a failure shows in the
  status line and the width stays for this run. A value outside 20 to 80 is a config
  error.
- If the release is lost, the next press ends the old drag without saving and is then
  handled as usual.
- The edge is drawn in `accent` while dragged.
- The width lives in the client: no protocol change. `view::layout` takes
  `Option<u16>` (`None` is the rail) in place of the old `wide_sidebar` flag.

## Consequences

- With `--host`, the width is saved on this machine, like the theme.
- Other attached clients get a new width at their next attach.
- There is no keyboard way to resize, short of editing the config.
- Agents get a size change for every column dragged over.
- Rows needed no change at 20 columns: badges, todos and the context gauge already drop
  out as room runs short.
