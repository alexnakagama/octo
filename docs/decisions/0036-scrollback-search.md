# ADR 0036: Search in scrollback

Status: Accepted
Date: 2026-12-12

Extends [ADR 0002](0002-screen-sync.md) (the client's copy of a pane).

## Context

Scroll mode could only move by line, page or to either end, so finding something in
an agent's output meant reading through up to 2000 rows.

## Decision

In scroll mode, `/` searches the focused pane as you type, `n`/`N` move between
matches and every visible match is highlighted.

**Client only.** The text comes from `PaneMirror`. No protocol, daemon, config or
dependency change.

**A sub-state of scroll mode** (`App.search`), not a new mode: the focus, workspace
and pane-removal code releases the mouse by checking `Mode::Scroll`, and another mode
would slip past it. `leave_scroll` clears it.

**Keys.**

- The search goes backwards: `/` finds the nearest match at or above the bottom of
  the view, `n` goes to older ones, `N` to newer. Both wrap around.
- Enter keeps the search; Esc drops it and restores the scroll position. Afterwards
  Esc drops the search first and a second Esc leaves scroll mode.
- `q` leaves, except while typing, where it is part of the query.
- A paste is flattened into one line.

**Matching** is plain text, row by row, with smart case. No regex.

**Highlights** are computed from the visible rows at draw time, so they stay right
while output arrives. The whole history is scanned only when the query changes or on
`n`/`N`.

**The current match** is kept as (row, column) of the view, not as a history line: at
the row cap old lines drop off and line numbers shift. Scrolling by hand or a new
snapshot clears it, and `n` then goes on from the view. A jump leaves the view alone
if the match is visible, else centers it.

## Consequences

- `n` means older, as in tmux after a backward search, not "down" as after `/` in vim.
- A match split across a wrapped row isn't found. Replayed history has lost its wrap
  marks anyway (ADR 0002).
- A program on the alternate screen has no history, so only its visible screen is
  searched.
- The `3/17` count is taken at the last jump and can lag behind new output.
- While output arrives at the bottom of the view, rows move under the current match,
  so its stronger highlight can end up on another match or on none until the next jump.
- Each keystroke scans up to 2000 rows.
- Not covered: searching several panes or the diff view, a shortcut from normal mode,
  search history.
- Checked by hand with a shell, `less` and Claude Code; `codex` was not installed, so
  it is unchecked.
