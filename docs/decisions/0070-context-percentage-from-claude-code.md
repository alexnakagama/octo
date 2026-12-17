# ADR 0070: Context percentage from Claude Code

Status: Accepted
Date: 2026-12-17

Amends [ADR 0069](0069-context-window-from-claude-code.md) (what the percentage is)
and [ADR 0068](0068-state-pulse-and-context-gauge.md) (what fills the gauge).

## Context

ADR 0069 made the gauge tokens ÷ `context_window_size`. It reasoned from an Opus 5.5
pane where it took the window to be 400k. In a pane checked since, Claude Code reported
`context_window_size` 1,000,000 and `used_percentage` 15 with 61k tokens in the window.
octo showed 6% (61k ÷ 1M), the user's own status line 15%.

`used_percentage` doesn't divide by the full window: 61k at 15% is about 400k, the room
before Claude Code compacts. That is the number that matters, since compacting is when
the agent loses context, and it is what users see in Claude Code's own status line.
The exact formula is Claude Code's and isn't documented here.

## Options considered

- Keep tokens ÷ window. Correct arithmetic, but it reads 2–3× lower than what Claude
  Code shows, and says nothing about how soon the agent compacts. Rejected.
- Compute the compaction threshold in octo. It's Claude Code's internal and can change.
  Rejected.
- Take `used_percentage` from the status line payload, as octo already does for the
  window size (chosen).

## Decision

- `ClientMsg::ContextWindow` becomes `{ pane, window: Option<u64>, used: Option<u8> }`.
  `octo statusline` sends it whenever the payload has a `context_window` object:
  `used` is `used_percentage` rounded and capped at 100, `None` when Claude Code gives
  none (a fresh conversation); a size of `None` or 0 keeps the known one.
- `TokenUsage` gains `used_percent: Option<u8>`. The pane's `UsageReader` keeps the
  last reported value, across a new conversation like the window, until the next
  report replaces or clears it.
- The TUI shows `used_percent` when it is known, else tokens ÷ window as before. The
  thresholds (80% warn, 95% error) and the bar are unchanged; the percentage no longer
  needs a known window.
- Codex panes don't run `octo statusline` and keep tokens ÷ window.

`PROTOCOL_VERSION` is 26.

## Consequences

- The sidebar and overview match Claude Code's status line and warn before compaction.
- The percentage and the token count come from different sources (the status line and
  the transcript) and can be a turn apart.
- After `/clear` the old percentage stays until Claude Code next runs its status line.
- Without the status line (managed settings, `OCTO_AGENT_HOOKS=off`), the gauge falls
  back to tokens ÷ window and reads lower than Claude Code.
