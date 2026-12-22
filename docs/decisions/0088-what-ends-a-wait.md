# ADR 0088: What ends a wait

Status: Accepted
Date: 2026-12-22

Amends [ADR 0003](0003-agent-state.md) (agent state) and
[ADR 0014](0014-mouse-support.md) (mouse passthrough).

## Context

Any input to a waiting pane made it idle. That included mouse movement forwarded to
a program that asked for it, so passing over an agent hid even an unanswered
permission prompt. In the other direction, Claude Code's `idle_prompt` notification
made an agent wait again after the user had already dealt with it.

## Decision

- **Mouse.** Only a press is `ClientMsg::Input`. Movement, drags, the wheel and
  releases go as `ClientMsg::Pointer`, which reaches the program but not the state.
  Releases are included because the click that focuses a pane still forwards its
  release. What a quiet program redraws right after isn't taken for work.
- **Reminder.** `idle_prompt` is `HookEvent::Reminder`: it turns working into waiting
  and is otherwise ignored, activity included. It isn't dropped, because Claude Code
  sends no `Stop` for an interrupted turn.
- **Seen.** When user input moves the focus, the TUI sends `ClientMsg::Seen` for the
  pane entered and the one left. The daemon makes it idle only if its activity is
  `TurnDone` and no menu is on screen. `elicitation_dialog` is now
  `ActivityKind::Question`, so it isn't mistaken for a finished turn.
- `PROTOCOL_VERSION` is 36.

## Consequences

- A turn that ends in the focused pane stays waiting until a key, a click or a change
  of focus, since the user may be away.
- Agents without hooks don't say why they wait, so looking at them settles nothing;
  they need a key or a click.
- Passing through panes on the way to another marks their finished turns as seen.
