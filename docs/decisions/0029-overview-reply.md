# ADR 0029: Reply to agents from the overview

Status: Accepted
Date: 2026-12-12
Amends: [ADR 0026](0026-overview-cards.md)

## Context

The overview shows what every agent is asking or has just said, but answering meant
focusing each one, typing, and finding the next. The TUI already sends input to any
pane and knows each agent's state and activity.

## Options considered

- A reply on the selected card that moves on to the next waiting agent (chosen).
- A new `Mode` for it: drawing, hit-testing and fading would each need another arm,
  and `Mode` would stop being `Copy`. `App.reply` sits on top of `Mode::Overview`.
- Type into the card as into a terminal: the card shows a crop of a screen laid out
  for another size, and `Esc` could not both cancel and reach the agent.

## Decision

**Opening.** `r` in the overview replies to the selected agent. It is refused, with a
flash, for shells and for agents that are working or exited. While a reply is open it
takes every key, clicks and the wheel are ignored, and removing its pane drops it.

**Kinds**, fixed when the reply opens:

- *Keys*, if the activity is `Permission`: `1`, `2` and `3` are sent as typed and
  `d` sends Esc (deny). `Esc` only cancels the reply. Refused in the list layout,
  which doesn't show the prompt.
- *Text*, otherwise: one line, without cursor movement, pasted and submitted with
  Enter 250 ms later (100 ms until Codex needed more), as a review is. It has the same refusals as a review.

**Stale replies.** A reply remembers the pane's `state_since` and activity. *Keys*
sends nothing and closes if either changed or the agent stopped waiting. *Text* sends
nothing if `state_since` changed, but keeps the text, so a second Enter sends it. It
ignores activity-only changes: Claude's idle notification follows `Stop` without a
state change.

**Moving on.** After sending, the selection goes to the next `Waiting` agent in the
order `Ctrl-B a` visits them (PR trouble doesn't count). If the answered agent wasn't
waiting, that is the first one; if nobody else is waiting, the selection stays.

The overview selection now follows its pane when the order changes. Pending Enters
are kept per pane, so a reply to one agent doesn't drop another's.

No protocol, config, theme or dependency change.

## Consequences

- Gains: a queue of waiting agents can be answered without leaving the overview.
- The keys depend on the agent's UI. With Claude Code 2.1.346 (Haiku,
  `--permission-mode default`, 160x45), `1` approved and `d` denied without Enter, a
  text reply was submitted and the card showed the command. A denied agent shows idle.
- Any input makes the daemon mark a waiting agent idle and clear its activity. After
  a digit the prompt ignores (`3` with two options), the prompt stays up on an agent
  octo calls idle, where `r` opens *Text* and its Enter could approve it.
- Agents without hooks (Codex) never report a permission prompt, so they get *Text*,
  whose Enter could accept one. Reviews have the same limit.
- Small cards may cut off the top of a prompt, and the activity text may not name the
  command.
- The stale check covers only what the client has received, not an update in flight.
- Not done: multi-line replies, replying to several agents at once, PR follow-up
  from a card.
