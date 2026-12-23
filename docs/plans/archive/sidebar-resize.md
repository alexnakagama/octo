Status: done 2026-12-23
# Sidebar resize
**Goal:** Drag the sidebar's right edge to set its width; octo keeps it in `config.toml`. Double-clicking the edge resets it.
**ADR:** new 0092 (task 6). Builds on 0014 (mouse), 0020 (config write-back), 0033 (rail).
## Decisions
- Stored as `sidebar_width` in `config.toml`, written like `theme` — chosen by the user; widens ADR 0020's "only `theme` is written" rule.
- Range 20–80, default 30; a hand-written value outside it is a config error — same as other keys.
- Drawn width is `min(sidebar_width, columns - 40)`; the saved value is untouched — a small terminal must not lose the preference.
- The 70-column rule for the full sidebar stays, whatever the width — keeps ADR 0033 as is.
- `layout` takes `Option<u16>` (`None` = rail) instead of the `wide_sidebar` bool — no extra argument at its callers.
- Dragging left past 14 columns snaps to the rail, 14–19 holds at 20; the rail's edge drags back out — chosen by the user.
- Ending on the rail saves nothing and restores the width from before the drag, so `Ctrl-B s` brings it back.
- Panes resize live while dragging, as with split dividers; the file is written once, on release, and only if the width changed.
- Double-click = two presses on the edge within 400 ms with no drag between: resets to 30, opens the full sidebar, saves if changed.
- Saving is silent; only a failure flashes. The edge is drawn in `accent` while dragged.
## Assumptions
- With `--host`, the width is saved on the local machine, like the theme.
- No keyboard way to resize and no protocol change.
- An attached client doesn't pick up a width saved by another one until it reattaches.
- The uncommitted grouped-sidebar default change stays in the tree; keep it out of this feature's diff.
## Touches
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs` (modify)
- `crates/octo-tui/src/{lib,app,view,help}.rs` (modify)
- `README.md`, `docs/architecture.md`, `docs/decisions/0020-theme-picker.md` (modify), `docs/decisions/0092-sidebar-resize.md` (new)
## Risks
- ⚠ Rows have only been designed for 30 columns. At 20, badges, todos and the context gauge must drop out without overlap (task 5 checks both sidebar orders).
- Live resizing sends agents many size changes in a row; if one redraws badly, send sizes only on release.
