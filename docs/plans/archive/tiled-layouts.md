Status: done 2026-12-11
# Tiled layouts
**Goal:** Show several panes at once in an automatic grid, with a zoom toggle back to today's single-pane view. Each PTY gets the size of its own tile.
**ADR:** none yet. Write `docs/decisions/0011-tiled-layouts.md` at the end (per-pane sizing is the hard-to-reverse part).

## Decisions
- Automatic grid, no manual splits: 1 → full, 2 → side by side, 3–4 → 2×2, n → ⌈√n⌉ columns. Keeps layout a pure function `(area, n) -> Vec<Rect>`.
- Visible set: every pane, up to `max_tiles` (default 4). Past the cap, a window of consecutive panes that contains the focused one. Zoomed: only the focused pane.
- Starts tiled. `Prefix z` toggles zoom. Config has top-level keys `layout = "tiled" | "zoomed"` and `max_tiles = N`; `RawConfig` has no `[ui]` table, so they stay top-level.
- Layout mode is client-only: nothing changes in the manifest or the daemon state.
- Protocol: `ClientMsg::Resize(Size)` becomes `Resize { default: Size, panes: Vec<PaneSize> }` with `PaneSize { pane: PaneId, size: Size }`. `PROTOCOL_VERSION` 5 → 6.
  - `default` is the full zoomed term area. The engine stores it in `inner.size` for new and restored panes. The client resizes a new pane to its tile as soon as it shows up in the layout.
  - Panes that aren't listed (off-screen, or unfocused while zoomed) keep their last size, so they don't redraw for nothing.
- Each tile has its own 1-row header (name + state), and the focused tile's header is highlighted. The cursor is drawn only in the focused tile. Scroll mode and the diff view apply to the focused tile only.
- A tile is at least 20 cols × 4 rows. If the area can't fit that many tiles, show fewer (the effective cap shrinks).
- Focus movement reuses `n`/`p`/arrows/`1`–`9`. Rejected: spatial (left/right/up/down) focus movement, which isn't needed for a grid this small.

## Assumptions
- ⚠ With several clients attached, the last resize wins *per pane* (today it's global). Two clients with different layouts will keep resizing shared panes back and forth, the same tradeoff as today.
- Toggling zoom resizes the focused agent, so it redraws. Acceptable.
- Mouse support (click to focus) is out of scope.
- Only the focused tile's mirror is scrollable. Unfocused tiles always show the live screen.

## Touches
- `crates/octo-protocol/src/{messages.rs,lib.rs,frame.rs}` (modify)
- `crates/octo-core/src/engine.rs` (modify)
- `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` (modify)
- `crates/octo-tui/src/{app.rs,view.rs,lib.rs}` (modify), `crates/octo-tui/src/grid.rs` (new)
- `crates/octo/src/{config.rs,main.rs}` (modify)
- `docs/architecture.md`, `docs/decisions/0011-tiled-layouts.md`

## Risks
- Resize storms: moving focus past the cap or toggling zoom sends a snapshot for every pane that changed size (up to 2000 scrollback rows each). Send only the sizes that changed.
- `draw_pane` assumes one `areas.term` (view.rs:145-196), and so do the "no pane"/exited overlays. Expect most of the churn there.
- Narrow terminals with the sidebar on: the 30-col sidebar plus the 20-col minimum tile can leave only one tile. That's correct behavior, but check it by hand.
