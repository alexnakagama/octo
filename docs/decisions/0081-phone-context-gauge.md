# ADR 0081: Context gauge and `/compact` chip on the phone page

Status: Accepted
Date: 2026-12-18

Extends [ADR 0063](0063-phone-agent-view.md) (phone agent view and quick replies),
[ADR 0067](0067-token-usage.md) (token usage) and
[ADR 0070](0070-context-percentage-from-claude-code.md) (context percentage from Claude
Code).

## Context

The TUI shows how full each agent's context is, but the phone page didn't. Someone away
from the computer couldn't see that an agent was nearly full, or easily compact it.

## Decision

**One percentage for both.** `percent()` moved from `octo-tui` to
`TokenUsage::percent` in `octo-protocol`, so the TUI and the page can't disagree. What
the agent reported wins, else the tokens in the window divided by its size. No wire type
changed, so `PROTOCOL_VERSION` stays.

**One new status field.** Each pane in `/api/status` has `"context"`: the percentage, or
`null` when unknown. The session's token total is left out.

**Gauge.** A short bar and `N%` at the end of the meta line, hidden when `context` is
`null`. It warns from 80 and turns red from 95, as in the TUI. The bar stops at full; the
number is the one reported.

**Chip.** From 80%, `/compact` is the first chip in the agent view, under the chips'
existing rules: not at a menu or permission prompt, not on a read-only device, not for
shells or exited agents. A configured `/compact` quick reply is left out while it shows.

- Compacting can't be undone, so like Stop it takes a second tap within 3 seconds
  ("Compact?"). Sending something else or closing the view resets it.
- It posts `/compact` through the existing reply route. While the agent works, it is
  queued until the turn ends.
- A known percentage is enough to offer it: usage is only known for Claude Code and
  Codex, and both accept `/compact`.

## Consequences

- The percentage stays at its old value until the agent replies again, so the gauge and
  chip linger after compacting.
- A `/compact` starts no turn octo sees, so a later queued prompt waits 5 seconds after
  it ([ADR 0046](0046-queued-prompts.md)) and could be typed while the agent is still
  compacting.
- For Codex, the percentage can differ from the one Codex shows (see below).

## Checked

Tests cover the percentage and the status field. For the page they only look for strings;
they don't run its JavaScript.

The page was tried by hand in headless Firefox at 390px wide, against a mock status
rather than the daemon. A long branch name wrapped beside the gauge, the colors changed
at 80 and 95, the bar stopped at 100%, the chip came first from 80%, its confirm expired
after 3 seconds and survived polls, the second tap posted `/compact`, and closing the
view or sending reset it.

`/compact` ran as a command in Claude Code 2.1.353 and Codex 0.177.4, both idle and
queued. It was sent with `octo send --queue`, which uses the same queue as the reply
route.

In one case Codex showed "Context 1% used" where octo computed about 5%, the same number
the TUI shows.

**Not tried:** a real phone, the reply route from a paired device, and the chips being
rebuilt while the chip is armed.

Nothing shipped differs from the plan.
