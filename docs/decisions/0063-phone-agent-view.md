# ADR 0063: Full-screen agent view and quick replies on the phone

Status: Accepted (amended by [ADR 0066](0066-phone-close-agent.md): a Delete button in the
view)
Date: 2026-12-16
Extends: [ADR 0052](0052-phone-reply.md) (reply from the phone view),
[ADR 0057](0057-phone-menu-choice.md) (menu choices from the phone),
[ADR 0062](0062-phone-spawn.md) (start an agent from the phone)

## Context

An agent's screen opened inline, inside its card, so on a phone the terminal got a small
box, the reply box scrolled away and the keyboard could cover it. The most common replies
are also the same few words, typed again each time.

## Decision

**The view.** Tapping a card turns that same row into a fixed full-screen layer: a header
with a back button, the terminal tail, then the diff button and the reply box at the
bottom. There is no second detail view, so the tail, diff and reply wiring are the ones
the row already had. Status updates reorder the other rows around the open one and never
move it, so it keeps its scroll position and focus. The view closes if its pane goes away.

**History.** Opening pushes a `#pane=<id>` entry, so the phone's back button or gesture
closes the view; Escape and `‹` do too. A `#pane=` link from a push, and a newly spawned
agent, open the same view.

**Keyboard and tail.** The layer's height and top come from `window.visualViewport`
(falling back to `100dvh`), which keeps the reply box above the on-screen keyboard. The
tail follows new output until the user scrolls up; then a "↓ new output" button jumps
back to the end.

**Quick replies.** `[web] quick_replies` is a list of phrases, by default `continue`,
`yes`, `run the tests` and `commit`; `[]` offers none. Config loading rejects more than 8
entries, an entry that is empty or over 40 characters after trimming, and control
characters. `/api/status` and the event stream carry the list as `"quick_replies"`, empty
unless this device may reply.

**The chips** sit above the reply box and send their phrase on one tap, as `{ text }`
through the same request as a typed reply, so there is no new route or gate. They are
hidden while the pane shows a menu or a permission prompt, and disabled while a send is
in flight. Sending one keeps a half-written reply in the box.

There is no protocol change.

## Consequences

- **A chip has no confirmation.** A mistap sends its phrase to the agent, and the
  defaults include `yes` and `commit`. Change or empty `quick_replies` to avoid that.
- Only one agent's screen can be open at a time.
- The page's tests are string checks on the HTML. The layout, history and keyboard
  handling need trying in a browser when they change.

## Checked

Automated tests cover the config key and its validation and the status field, plus string
checks for the page's wiring. The view was tried by hand on a real phone on 2026-12-16.

Compared with the plan: chips are also hidden at a permission prompt, which takes keys
rather than text, and a chip send doesn't clear a draft.
