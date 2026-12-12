Status: done 2026-12-11
# Copy text from a pane
**Goal:** Drag with the left button inside a pane to select its text, release to copy it to the system clipboard. The selection never includes the sidebar, headers or other splits.
**ADR:** to be written as `docs/decisions/0022-copy-selection.md`; amends [ADR 0014](../../decisions/0014-mouse-support.md)
## Decisions
- Client only: the text comes from the pane's `PaneMirror`. No protocol change, no `PROTOCOL_VERSION` bump.
- Pressing clones the pane's `vt100::Screen`, and that frozen copy is drawn until release. Agents print constantly; without it the text would move under the pointer.
- Selection positions are lines of the frozen history (0 = oldest), not screen rows, so a selection can be longer than the pane.
- Linear selection like a terminal's: wrapped rows are joined, trailing blanks are trimmed, wide chars are taken whole.
- Release copies, flashes `copied N lines` and clears the selection. A press without a drag copies nothing and keeps doing what it does today.
- Dragging past the top or bottom edge scrolls one line per drag event and per tick (100 ms); the wheel scrolls too. Any key or a paste cancels, and Esc is not passed on.
- Programs that asked for the mouse keep getting drags in normal mode. To select there, enter scroll mode first (prefix `[`), which already turns passthrough off.
- Clipboard: always write OSC 52 (works over SSH), and also run a native tool if there is one, because some terminals ignore OSC 52. Tool: `pbcopy` on macOS, `wl-copy` with `WAYLAND_DISPLAY`, else `xclip` or `xsel` with `DISPLAY`.
- OSC 52 comes from crossterm's `osc52` feature (`CopyToClipboard`), not our own base64.
## Assumptions
- ⚠ Copy on release, with no separate copy key and no config key.
- ⚠ Out of scope: keyboard selection, double/triple click, block selection, selecting in the diff view.
- With `mouse = false`, selecting works only in scroll mode, where capture is on.
## Touches
- `crates/octo-tui/src/select.rs` (new), `crates/octo-tui/src/clipboard.rs` (new)
- `crates/octo-tui/src/{app,view,widget,lib}.rs`, `Cargo.toml`, `crates/octo-tui/Cargo.toml`
- `docs/agents.md`, `docs/architecture.md`, `docs/decisions/`
## Risks
- Cloning a pane with 2000 history rows on each press may be noticeable on very wide panes. If so, clone on the first drag instead.
- OSC 52 can't report failure, and a missing native tool is silent, so the flash can say "copied" when nothing was.
- tmux and other multiplexers around octo may drop OSC 52; the native tool covers local sessions only.
- The `crossterm` version must match the one ratatui uses (0.29), or its feature won't apply.
