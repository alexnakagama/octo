Status: done 2026-12-15

# Phone view: colored screen and worktree diff
**Goal:** The phone page shows the screen tail with the terminal's colors and attributes, and a read-only diff of an agent's worktree.
**ADR:** extends `docs/decisions/0051-phone-view.md`, `0055-device-pairing.md`; diff source `0037-diff-file-panel.md`

## Decisions
- Server sends styled JSON runs, not ANSI. The page builds `<span>`s with `textContent` and classes or inline colors, so the no-markup rule (test `page_never_parses_text_as_markup`) still holds.
- Styling is read from vt100 cells in `octo-core` (`Emulator::styled`). The core gets its own `StyledLine`/`Run`/`Color` types, so `vt100` types don't leak and nothing changes on the wire (no `PROTOCOL_VERSION` bump: the web API isn't the postcard protocol).
- `/api/panes/<id>/tail` keeps its route but returns `application/json` `{"lines":[[run,…],…]}`. The page ships in the same binary, so there is no compatibility concern.
- Run JSON is compact: `{"t":text,"fg":c,"bg":c,"b":1,"i":1,"u":1,"r":1}`, keys left out when default. `c` is a palette index `0–255` or `"#rrggbb"`. Inverse is resolved on the page.
- Adjacent cells with equal attributes are merged into one run, and trailing default-styled blanks are trimmed.
- New `GET /api/panes/<id>/diff` returns JSON `{"text":…, "truncated":bool}`, capped at 256 KiB (`WEB_DIFF_BYTES`) on a char boundary. Read-only devices may call it (it's a read).
- Errors: unknown pane → 404; no worktree or a git failure → 422 with the reason as text (same as reply).
- Page diff view: one element per line, with class `add`/`del`/`hunk`/`file` by prefix. Shown behind a "Diff" button only when `changes` is present.
- Kept 2 s polling. SSE is out of scope.
- Rejected: raw ANSI parsed in JS (more JS, and the page would need an escape parser).

## Assumptions
- vt100 0.18 `Screen::cell(row,col)` gives `fgcolor`/`bgcolor`/`bold`/`italic`/`underline`/`inverse` (cell.rs:153-159). History is reached the same way `Emulator::text` does it (clone + `set_scrollback`).
- ⚠ Scrolling a clone once per history row costs O(history). `styled` must only visit the last `max` rows, not the whole history.
- ⚠ Wide chars: skip `is_wide_continuation()` cells so text isn't doubled.
- The 300-line tail as JSON stays well under 1 MiB (default runs omit keys).

## Touches
- `crates/octo-core/src/term.rs`, `pane.rs`, `engine.rs`, `lib.rs` (modify)
- `crates/octo-server/src/web.rs` (modify), `crates/octo-server/src/web/index.html` (modify)
- `README.md` (phone section), `docs/decisions/0056-phone-screen-view.md` (new)

## Risks
- `answer` runs synchronously in the async `serve` (web.rs:367-393), and `git diff` blocks a tokio worker. This is the same as `connection.rs:191`. If it shows up in practice, move the Diff arm into `spawn_blocking`.
- A 256-color/RGB palette on a dark page: index 0–15 need a CSS palette that fits the page theme. The rest is computed (6×6×6 cube + grayscale).
- Full-screen TUIs (alternate screen) have no history. The tail is then only the screen, the same as today.
