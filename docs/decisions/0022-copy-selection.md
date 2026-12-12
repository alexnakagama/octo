# ADR 0022: Copy text from a pane

Status: Accepted
Date: 2026-12-11

Amends [ADR 0014](0014-mouse-support.md).

## Context

With mouse capture on, the only way to copy was the terminal's own selection
(Shift+drag in most emulators). It knows nothing about octo's layout, so it takes the
sidebar, headers and neighbouring splits along.

## Options considered

- Leave it to the terminal, with `mouse = false` as the way out: loses clicking and
  still selects across splits.
- Extract the text in the daemon: needs a protocol change for text the client already has.
- Select in the client from the pane's `PaneMirror` (chosen).

## Decision

Selecting:

- A left press in a pane's terminal area (Normal or Scroll mode) clones its
  `vt100::Screen`. A drag from there selects, and release copies, flashes
  `copied N lines` and clears the selection. A press on another tile focuses it and
  can select in the same drag. A press without a drag, or a blank selection, copies nothing.
- The frozen copy is drawn until release, without the cursor, so output arriving
  meanwhile doesn't move the text.
- Selection ends are lines of the frozen history, so a selection can be longer than
  the pane. Dragging past the top or bottom edge scrolls one line per drag event and
  per tick (100 ms); the wheel scrolls too.
- Selection is linear, like a terminal's: wrapped rows are joined, trailing blanks
  trimmed, wide characters taken whole. Selected cells toggle reverse video.
- A key, a paste, opening the diff, or the pane losing focus, being removed or being
  resized cancels it. Esc is not passed on; other keys are handled as usual.
- Programs that asked for the mouse keep their drags in Normal mode. To select
  there, enter scroll mode first (prefix `[`).

Clipboard:

- OSC 52 is always written (it works over SSH), using crossterm's `osc52` feature.
- A native tool also runs when there is one, since some terminals ignore OSC 52:
  `pbcopy` on macOS, else `wl-copy` with `WAYLAND_DISPLAY`, else `xclip` or `xsel`
  with `DISPLAY`.

Client only: no protocol change, no config key.

## Consequences

- Neither way reports failure, so the status line can say `copied` when nothing
  arrived.
- tmux and other multiplexers around octo may drop OSC 52; the native tool only
  covers local sessions.
- Each press in a selectable pane clones its screen and history (up to 2000 rows).
  If that is noticeable on wide panes, clone on the first drag instead.
- With `mouse = false`, selecting works only in scroll mode, where capture is on.
- No keyboard, word, line or block selection, and none in the diff view.

## Deviations from the plan

- A row that ends early because a wide character moved to the next line isn't marked
  wrapped by `vt100`, so it copies as a line break.
- Without `wl-copy`, a Wayland session with `DISPLAY` falls back to `xclip` or `xsel`.
- The manual check was run inside tmux with simulated mouse events, a stub `wl-copy`
  and `nvim`. A real terminal and `wl-paste` were not checked.
