Status: done 2026-12-11
# Mouse support
**Goal:** Use the mouse everywhere in the TUI: click to focus a tile or sidebar entry,
wheel to scroll back, click rows in the waiting list, click a header to zoom, and pass
mouse events to programs in a pane that asked for them.   **ADR:** `docs/decisions/0014-mouse-support.md` (written last)

## Decisions
- Hit-testing is a pure function `view::hit(app, screen, col, row) -> Option<Target>` that
  recomputes the layout with the same helpers `draw` uses. App keeps no rects, so
  drawing and clicking can't disagree, and both stay unit-testable.
- `App::on_mouse(ev, target) -> Vec<Action>` is pure, like `on_key`. lib.rs only
  calls `hit` and then `on_mouse`.
- With `mouse = true` (the default), capture is on for the whole session. Scroll
  mode stops sending `SetMouseCapture`. With `mouse = false`, today's behavior stays exactly as is
  (capture only during scroll mode).
- Mouse passthrough: if the focused pane's `vt100::Screen::mouse_protocol_mode()` isn't
  `None` and it isn't in scroll mode, events inside its terminal area are encoded
  (`keys::encode_mouse`, SGR or default encoding, coordinates relative to the tile) and sent as
  the existing `ClientMsg::Input`. No protocol change.
- Wheel over a tile with no mouse mode: focus it, enter scroll mode and scroll. Scrolling down to
  offset 0 leaves scroll mode. Wheel inside the diff view scrolls the diff, and in the overview
  it moves the selection.
- Clicking the header of the already-focused tile toggles zoom. Clicking another tile's header or
  body focuses that tile (and leaves scroll mode on the old one, as focus changes do today).
- Overview: clicking a row focuses that pane and closes the list (same as Enter). Clicking outside
  the list closes it.
- Out of scope: clicks in the spawn menu and the confirm dialog, dragging to resize, double-click.

## Assumptions
- Shift+drag still gives the terminal's own text selection with capture on (true for
  most terminal emulators) ⚠ document it; `mouse = false` is the way out.
- Clicks in Prefix/Spawn/Confirm modes are ignored (they don't cancel the mode).
- A click that only focuses a tile isn't forwarded to the pane's program; only clicks on the
  already-focused tile are.

## Touches
- `crates/octo-tui/src/view.rs` (Target, hit, sidebar_rows, overview_area)
- `crates/octo-tui/src/app.rs` (on_mouse, `mouse` flag, scroll capture)
- `crates/octo-tui/src/keys.rs` (encode_mouse)
- `crates/octo-tui/src/lib.rs` (TuiOptions.mouse, enable at start, dispatch)
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs` (`mouse` key)
- docs: `docs/decisions/0009-config-file.md`, `docs/architecture.md`, README/keys help if listed

## Risks
- Sidebar entries can be 2 lines tall (stats line). `sidebar_rows` must be the one
  source for both drawing and hit-testing, or clicks will be off by one row.
- Old X10 (default) encoding can't express columns > 223; drop those events.
- Clicks while a resize is in flight may use a stale layout; harmless (worst case wrong focus).
