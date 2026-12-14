# ADR 0046: Queued prompts

Status: Accepted
Date: 2026-12-13
Amends: [ADR 0029](0029-overview-reply.md) (a working agent can be replied to)

## Context

While an agent works, the next instruction is often already known, but typing it meant
watching for the turn to end. Builds on [agent activity](0016-activity-detail.md),
[`octo send`](0012-scripting.md) and [replies from the overview](0029-overview-reply.md).

## Options considered

- **Queue in the daemon** (chosen): it survives detach, works from `octo send`, and
  every attached client sees the same queue.
- Queue in the TUI: lost on detach and invisible to scripts.
- A `SetQueue { items }` message to edit the queue: it races with delivery and could
  add a sent prompt back.

## Decision

**Queue.** `PaneState` holds a FIFO of prompts, mirrored in `PaneInfo.queued`.
`Engine::queue` refuses empty text, shells and exited panes. The queue is dropped when
the program exits and is not saved across a daemon restart.

**Delivery** (`PaneState::deliver`, under the pane lock as in
[ADR 0002](0002-screen-sync.md)) is tried after a hook is applied, on each tick and
right after queueing, so a prompt queued to an idle agent is sent at once. The head is
sent only if all of these hold:

- the agent is `Waiting` or `Idle`;
- its activity is not `Permission`;
- it asked for bracketed paste, so that lines aren't submitted one by one;
- it has been seen working since the previous delivery (one prompt per turn).

The text is pasted without its escape characters (one could end the paste early), and
`\r` follows 250 ms later (`ENTER_DELAY`), whatever the state is by then. A delivery
counts as user input.

**Permission prompts.** Any key typed at one holds the queue until the agent is seen
working again: the keypress clears the `Permission` activity while the dialog may
still be on screen.

**Protocol** (version 19): `PaneInfo.queued`, `ClientMsg::Queue { pane, text }` and
`ClientMsg::ClearQueue { pane }`.

**CLI.** `octo send --queue <pane> "<text>"`; it can't be combined with `--no-enter`.

**TUI.**

- `r` in the overview on a working agent opens the reply box in queue mode.
- `Ctrl-B e` ("Queue prompt") opens that box for the focused agent, on its overview
  card. `Ctrl-B E` ("Clear queue") drops its queue; the palette lists it only when
  something is queued.
- A queued prompt is one line, like a text reply.
- `✉ N` shows in the sidebar, the tile header and on the overview cards and list. A
  card with room also shows the next prompt, dimmed.

## Consequences

- Agents without hooks reach `Waiting` by heuristics and never report a permission
  prompt, so a queued prompt can be typed mid-turn or into such a prompt, and its
  Enter could accept it.
- Whatever is already typed in the agent's input box is submitted together with the
  queued prompt.
- A delivered prompt that starts no turn octo sees, such as a slash command, holds the
  rest of the queue for 5 s after its Enter (`TURN_START_TIMEOUT`, added 2026-12-14
  after a phone reply stayed queued behind `/clear`). A turn that takes longer to
  start could get the next prompt typed into it.
- If a permission prompt is dismissed without the agent going back to work, the rest
  of the queue stays held. "Clear queue" releases the hold and drops the queued
  prompts.
- There is no editing or removing of a single prompt.

## Deviations from the plan

- The one-per-turn rule was made explicit (`awaiting_turn`): a delivery counts as
  input, which leaves the agent `Idle`, and the next prompt would follow at once.
- The hold after a key typed at a permission prompt is new.
- Escape characters are stripped from the pasted text.
- Added `CoreError::Queue`.
- The palette commands also got prefix keys (`e`/`E`), as every command has one, and
  queueing from them opens the overview on the agent's card.
- The overview list shows `✉ N` too.
