Status: done 2026-12-18
# Phone agent controls: ⋯ sheet and one-line reply bar

**Goal:** In the phone's agent view, move "Delete agent" from the reply controls to a bottom sheet behind a `⋯` button, and turn the reply box into a one-line bar that grows as you type.   **ADR:** to write, 0080 (amends [0061](../../decisions/0061-phone-stop.md), [0063](../../decisions/0063-phone-agent-view.md), [0066](../../decisions/0066-phone-close-agent.md))

## Decisions
- Page only: no route, status JSON or protocol change. `close_pane` (`web.rs:1070`) already accepts shells and exited panes.
- `⋯` shows on every open agent, shells and exited included, when `status.reply` is on.
- One page-wide `<dialog id="sheet">` opened with `showModal()`, not one per row: focus trap, backdrop and top layer come free.
- Delete keeps its two taps within 3 s. The sheet says what is lost and has its own error line, since the reply note is hidden for shells.
- The "kept" notice (200 body) shows in a page-wide `#toast`, because the row is gone by then.
- Enter adds a new line; only the send button sends (user's choice).
- The growing textarea is sized in JS; CSS `field-sizing` isn't in every phone browser.
- Stop keeps its text and its confirm tap, as a small button in the bar, so it isn't mistaken for Send.

## Assumptions
- The phone's back gesture closes the sheet and the agent view together. Escape or a backdrop tap closes only the sheet.
- Stop stays reachable when a menu or permission prompt hides the text box, as today.
- Numbered answer buttons, tabs and list cards are out of scope.

## Touches
- `crates/octo-server/src/web/index.html` (modify), `crates/octo-server/src/web.rs` (page tests only)
- `README.md`, `docs/architecture.md`, `docs/decisions/0080-phone-agent-controls.md` (new)

## Risks
- Tests only check strings in the page; they don't run its JavaScript. Task 4 is the real check.
- `.bar` is already the todo progress bar: name the reply bar `.compose`.
- The sheet's Escape also reaches the page's `keydown` listener, which would close the view too.
- ⚠ The keyboard shrinks only the visual viewport on iOS: blur the textarea before opening the sheet.
