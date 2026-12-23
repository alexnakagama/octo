# ADR 0096: Thin context gauge

Status: Accepted
Date: 2026-12-23

Amends [ADR 0068](0068-state-pulse-and-context-gauge.md) (how the context gauge looks).

## Context

The gauge, `▰▰▰▰▱ 62% · 120k`, took 16 columns of the sidebar's second line, which the
activity needs more. It was green until 80%, so it drew the eye when nothing was wrong,
and it looked the same as the todo progress next to it.

## Decision

The gauge is a thin line: `━━━╌╌ 62%`.

- **Five cells, filled by halves** (`╸`) to the nearest one, instead of whole cells
  rounded up. Any use at all fills at least half a cell.
- **Neutral until it matters:** the line is `tab` below 80%, `warn` from 80% and `error`
  from 95%. The thresholds don't change.
- **The session's tokens show only from 80%**, if they fit: `━━━━╸ 91% · 182k`.
- With less room the tokens go first, then the line, then the percentage, as before.
  Without a known percentage it is still the tokens alone.
- **Where:** the sidebar and the overview cards. Todo progress and change stats keep
  `▰▱`. The phone view has its own gauge and doesn't change.

No protocol, daemon, config or theme changes.

## Consequences

- Below 80% the activity gets 7 more columns, and the token count isn't shown.
- On an overview card the line sits on the bottom border, which is also a line. A space
  and its color set it apart.
- `╸` and `╌` must exist in the terminal font.
