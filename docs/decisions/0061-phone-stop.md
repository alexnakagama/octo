# ADR 0061: Stop a working agent from the phone

Status: Accepted (amended by [ADR 0066](0066-phone-close-agent.md): an agent can also be
closed)
Date: 2026-12-16
Amends: [ADR 0052](0052-phone-reply.md) (reply from the phone view)

## Context

The phone view could answer an agent that was waiting, but not halt one that was working.
A run going the wrong way kept going until someone got back to the computer.

## Decision

The reply route takes one more key: `{"since": <ms>, "key": "stop"}`. There is no new
route, so it sits behind the same gates as any other reply: replies turned on, Tailscale
([ADR 0054](0054-reply-needs-tailscale.md)), and a paired device that isn't read-only
([ADR 0055](0055-device-pairing.md)).

It goes through a new `Engine::interrupt`, which checks and sends under one pane lock and
writes a single Esc:

| Pane | Result |
|---|---|
| Working since `since` | Esc is sent; 204 |
| State changed since `since` | Nothing is sent; 409 |
| Not working, or a shell | Nothing is sent; 422 |

Esc is what stops a turn in both Claude Code and Codex. Ctrl-C would clear the input or
quit Claude Code. Custom agent profiles get Esc too, and may ignore it.

**The page** shows a Stop button under an open screen tail while the agent is working and
replies are allowed. The first tap turns it into "Confirm stop?" for 3 seconds, and a tap
in that time sends the key. The text box stays, so a reply can still be queued.

Push notifications get no Stop action: they are sent when an agent waits or finishes, when
there is nothing to stop. There is no protocol change.

## Consequences

- **204 means Esc was written, not that the turn stopped.** Claude Code fires no Stop hook
  after an interrupt, so octo may keep showing the agent as working until hooks or
  heuristics catch up. Stopping again in that time sends another Esc or gets a 409 or 422.
- **Queued prompts are left alone** ([ADR 0046](0046-queued-prompts.md)). If the agent goes
  idle after the interrupt, a prompt already in its queue may be sent and start a new turn.
- The check is on octo's state, not the screen. If the agent opened a dialog that octo
  hasn't noticed yet, the Esc may dismiss the dialog instead of stopping the turn.

## Checked

Automated tests cover `Engine::interrupt` and the route (204, 403, 409, 422). The page's
JavaScript isn't run by tests; they only check that it contains the key. **It was not
tried on a real phone, or against a running Claude Code or Codex.**
