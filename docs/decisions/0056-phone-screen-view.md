# ADR 0056: Phone screen view with colors and diff

Status: Accepted. Amended by [ADR 0059](0059-phone-live-updates.md) (SSE replaces
polling, which stays as the fallback).
Date: 2026-12-15
Amends: [ADR 0051](0051-phone-view.md) (phone view)
Extends: [ADR 0055](0055-device-pairing.md) (device pairing),
[ADR 0037](0037-diff-file-panel.md) (diff source)

## Context

The phone page showed a pane's screen tail as plain text, so colors and attributes were
lost, and there was no way to see what an agent had changed in its worktree.

## Decision

**Styled tail.** `GET /api/panes/<id>/tail` keeps its route but now returns
`application/json`: `{"lines":[[run,…],…]}`. A run is
`{"t":text,"fg":c,"bg":c,"b":1,"i":1,"u":1,"r":1}`, with keys left out when default.
`c` is a palette index `0–255` or `"#rrggbb"`. The page resolves inverse (`r`). It ships
in the same binary, so the changed response type breaks nothing.

**Styling comes from the emulator.** `Emulator::styled(max)` in `octo-core` reads vt100
cells and returns the last `max` rows of history and screen. The core has its own
`Color`, `Run` and `StyledLine` types, so no `vt100` type leaks. Equal-attribute cells
are merged, wide-character continuation cells are skipped and trailing blank rows are
trimmed. Only the last `max` rows are visited, not the whole history. It is reached
through `PaneState::styled` and `Engine::styled_tail`, under the pane lock like
`capture` (ADR 0002). The web API isn't the postcard protocol, so `PROTOCOL_VERSION`
is unchanged.

**No markup.** The server sends JSON, not ANSI. The page builds `span`s with
`textContent`; colors come from CSS variables (`--c0…--c15`), a computed palette for
16–255, and `#rrggbb` only after a `/^#[0-9a-f]{6}$/` check.
`page_never_parses_text_as_markup` still holds.

**Diff.** `GET /api/panes/<id>/diff` returns `{"text","truncated"}`, cut at 256 KiB
(`WEB_DIFF_BYTES`) on a char boundary. An unknown pane is 404; no worktree or a git
failure is 422 with the reason as text. Read-only devices may call it. `/api/status`
gains per pane `"changes": {"added","removed","files"}` or `null`. The page shows a
"Diff" button with `+added −removed` only when `changes` is set, fetches the diff once
per open, and colors lines by prefix (`add`, `del`, `hunk`, `file`).

Polling stays at 2 s; SSE is out of scope (added later in
[ADR 0059](0059-phone-live-updates.md)).

## Consequences

- `git diff` runs synchronously inside the async `serve`, blocking a tokio worker, as
  in `connection.rs`. If it matters, move it to `spawn_blocking`.
- Full-screen TUIs on the alternate screen have no history, so their tail is only the
  screen, as before.
- The diff is capped, so a large change is shown cut, with a note.
- Terminal output and diffs can contain secrets; the same device auth as the rest of
  the page applies, and read-only devices can read the diff.

## Verification

Covered by unit tests (`term::tests::styled`, `web::tests`) and a headless render. It
was **not tried on a real phone**.
