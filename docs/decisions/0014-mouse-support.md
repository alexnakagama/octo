# ADR 0014: Mouse support

Status: Accepted
Date: 2026-12-11

## Context

Mouse capture was on only during scroll mode (wheel scrolled the focused pane).
Focusing a tile, picking a sidebar entry or a row of the waiting list needed keys.

## Decision

- New config key `mouse` (default `true`; [ADR 0009](0009-config-file.md)), passed as
  `TuiOptions.mouse` and stored as `App.mouse`. With `true`, capture is on for the whole
  session and scroll mode no longer sends `SetMouseCapture`. With `false`, the old
  behavior stays: capture only during scroll mode.
- Hit-testing is a pure function, `view::hit(app, screen, col, row) -> Option<Target>`
  (`Sidebar`, `Header`, `Term`, `Diff`, `OverviewRow`, `OverviewOutside`). It recomputes the
  layout with the helpers `draw` uses (`sidebar_rows`, `overview_area`), so drawing and
  clicking can't disagree and `App` keeps no rects. In Overview mode only the overlay is tested.
- `App::on_mouse(ev, target) -> Vec<Action>` is pure, like `on_key`; `lib.rs` only calls
  `hit` and then `on_mouse`.
- Left press: sidebar entry, header or body of another tile focuses it (leaving scroll
  mode on the old one); the header of the focused tile toggles zoom; an overview row
  focuses that pane and closes the list; a click outside the list closes it. Prefix,
  Spawn and Confirm modes ignore clicks; spawn menu, confirm dialog, dragging and
  double-click are out of scope.
- Wheel: over a tile without a mouse mode it focuses the tile, enters scroll mode and
  scrolls 3 lines per notch; reaching offset 0 leaves scroll mode. In the diff view it
  scrolls the diff, in the overview it moves the selection.
  A tile with no history stays live. A full-screen program (alternate screen) without a
  mouse mode gets 3 arrow keys per notch, as most terminals do. A program with a mouse
  mode gets the wheel even if its tile wasn't focused.
- Passthrough: if the focused pane's program set a mouse protocol mode and the pane
  isn't in scroll mode, events in its terminal area go to it through the existing
  `ClientMsg::Input` (`keys::encode_mouse`, SGR or default encoding, coordinates
  relative to the tile). A click that only focuses a tile isn't forwarded. Default
  encoding can't express columns/rows > 223; those events are dropped. No protocol change.
- Shift+drag still gives the terminal's own text selection in most emulators; `mouse = false`
  is the way out where it doesn't. A plain drag inside a pane now selects and copies that
  pane's text only ([ADR 0022](0022-copy-selection.md)).

## Consequences

- Sidebar entries are 1–2 rows tall; `sidebar_rows` is the single source for drawing and
  hit-testing.
- A click during a resize may use a stale layout; worst case it focuses the wrong tile.

## Deviations from the plan

- `Config` gained a manual `Default` impl (needed because `mouse` defaults to `true`).
- The manual check in task 7 (real terminal, `vim` with `:set mouse=a`) was not run;
  behavior is covered by unit tests only.
