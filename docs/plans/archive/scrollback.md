Status: done 2026-12-11
# Scrollback and scroll mode
**Goal:** Let the user scroll back through a pane's history (Ctrl-Space `[`), and keep that history across attach, resize and lag resync by having the daemon replay it in `Snapshot`.   **ADR:** extends [0002](../../decisions/0002-screen-sync.md)

## Decisions
- Daemon keeps 2000 rows per pane (`SERVER_SCROLLBACK`, same as the client's `SCROLLBACK`). Today every resize/resync `reset`s the mirror and wipes client history; server history fixes that too.
- History goes at the front of `Snapshot.data`, not in a new field. `data` still means "bytes for a fresh parser", old clients still work, so no `PROTOCOL_VERSION` bump. (Rejected: a separate `history` field, which needs a bump and gains nothing.)
- Encoding: vt100 0.18 can't serialize scrollback, so walk it on a cloned `Screen`. For k = len..1: `set_scrollback(k)`, take the first `rows_formatted(0, cols)` row, add `ESC[m\r\n`. Then `ESC[{rows};1H` + `\n` × min(N, rows-1) to push the last rows into scrollback. `state_formatted()` follows and redraws the visible screen.
- The scroll offset lives in the client mirror (`screen_mut().set_scrollback`). vt100 already keeps the view still while new output arrives (`grid.rs` scroll_up bumps the offset), and `TermView` renders the visible rows.
- Mouse capture is on only while in scroll mode (`Action::SetMouseCapture(bool)`), so normal terminal selection keeps working outside it. The wheel can't start scroll mode.
- Scroll mode keys: PgUp/PgDn (a page), k/j or ↑/↓ (a line), g/G (top/bottom), wheel (3 lines), q/Esc (leave and snap to live). Nothing is forwarded to the pane while in scroll mode.

## Assumptions
- ⚠ vt100's `ESC[H ESC[J` (start of `state_formatted`) clears the screen without pushing rows to scrollback. The task 1 round-trip test proves it.
- Lines that wrapped come back as separate hard lines. That's fine at the same width.
- `Screen` is `Clone` (screen.rs:81). Cloning 2000 rows per snapshot is cheap enough.

## Touches
- `crates/octo-core/src/term.rs` (modify)
- `crates/octo-server/tests/attach.rs` (modify)
- `crates/octo-tui/src/{mirror.rs,app.rs,lib.rs,view.rs}` (modify)
- `docs/architecture.md`, `docs/decisions/0002-screen-sync.md` (modify)

## Risks
- Snapshot size: about 2000 × (100–300 B) per pane, sent for every pane on each resize. A window-drag resize storm could push MBs. If it's noticeable, debounce resize in the TUI (out of scope here).
- Server memory: about 2000 trimmed rows per pane. Watch it with many panes.
- A resize resets the vt100 offset (grid.rs:89-94), so the mirror must restore it after `reset`.
