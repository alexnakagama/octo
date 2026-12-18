# ADR 0080: Phone agent controls in a sheet and a one-line reply bar

Status: Accepted
Date: 2026-12-18

Amends [ADR 0061](0061-phone-stop.md) (stop a working agent from the phone),
[ADR 0063](0063-phone-agent-view.md) (full-screen agent view and quick replies) and
[ADR 0066](0066-phone-close-agent.md) (close an agent from the phone).

## Context

In the phone's agent view, a full-width "Delete agent" button sat among the reply
controls, which took room from the output and put a destructive action beside everyday
ones. Because the page hides those controls for shells and exited agents, neither could
be deleted. The reply box was two lines tall whether or not anything was typed.

## Decision

This changes the page only. No route, status JSON or protocol changes: the close route
already accepted shells and exited panes.

**Delete is in a sheet.** A `⋯` button at the top right of the agent view opens a bottom
sheet with the agent's name, what deleting does, "Delete agent" and "Cancel". It shows
for every open agent, shells and exited ones included, when replies are on for the
device.

- There is one `<dialog>` for the whole page, opened with `showModal()`, so the focus
  trap, backdrop and top layer come from the browser.
- Delete still takes two taps within 3 seconds. Errors show in the sheet, since a shell
  has no reply note.
- When the worktree or branch is kept, the notice shows in a page-wide toast for
  6 seconds or until tapped. It outlives the row, which is gone by then.
- Opening the sheet blurs the reply box, because the on-screen keyboard could cover a
  sheet at the bottom of the page.
- Escape, Cancel or a tap above the sheet closes only the sheet. History back closes the
  sheet and the agent view together.

**The reply box is a one-line bar.** The text box, Stop and a round `↑` send button share
one rounded row.

- The box grows with its text up to 132px, then scrolls. The page's JavaScript sizes it,
  because not every phone browser has CSS `field-sizing`.
- Enter adds a new line. Only `↑` sends.
- Stop keeps its word and its second tap ("Stop?" for 3 seconds), so it isn't taken for
  Send. It stays in the bar when a menu or permission prompt hides the box.

## Amendments

- **ADR 0061:** Stop is a small button in the reply bar, and its confirm label is "Stop?"
  instead of "Confirm stop?". What it sends is unchanged.
- **ADR 0063:** the pinned reply box is now the bar. The chips stay above it.
- **ADR 0066:** Delete moved from the reply controls to the sheet. Shell and exited panes
  can now be deleted from the phone, and the "kept" notice is now seen. The route and its
  gates are unchanged.

## Consequences

- There is still no undo.
- Deleting takes one more tap: `⋯`, then two on Delete.
- A tap beside the sheet, on a window wider than 680px, doesn't close it. Only a tap
  above it does.

## Checked

Tests only look for strings in the page; they don't run its JavaScript.

It was tried by hand in headless Firefox in a 390×800 frame. The box grew and shrank,
Stop's confirm expired, a permission prompt showed only 1, 2, 3 and Deny, Escape and a
backdrop tap closed only the sheet, and a shell, an exited agent and an agent with
uncommitted changes were deleted. History back closed the sheet and the view. **It was
not tried on a real iOS or Android device**, so the on-screen keyboard, safe areas and
back gesture are untested.

Compared with the plan, there is one difference: the backdrop tap counts only above the
sheet, as noted under Consequences.
