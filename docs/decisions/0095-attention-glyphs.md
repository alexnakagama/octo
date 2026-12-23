# ADR 0095: Glyphs that say why an agent needs you

Status: Accepted
Date: 2026-12-23

Amends [ADR 0032](0032-grouped-sidebar.md) (grouped sidebar) and
[ADR 0033](0033-slim-sidebar.md) (rail).

## Context

Every agent that needed the user had the same `●` in the sidebar. A permission prompt,
which stops the work until it is answered, looked like a finished turn, which can wait.
The reason was only in the truncated text of the second line, and the rail has no text.

## Decision

| Glyph | Reason | Color |
|---|---|---|
| `!` | waiting for permission | `waiting` |
| `?` | asks something in a dialog | `waiting` |
| `●` | finished its turn, or gave no reason | `waiting` |
| `⇡` | not waiting, but its pull request is in trouble | as the PR label: `error` for failing checks, `waiting` for requested changes |

- **A wait comes before the pull request**: an agent with both shows why it waits.
- **Where:** the sidebar in both orders, the rail and the board, which share
  `sidebar_glyph`. The overview, navigator and status line keep the state glyph.
- **Counts keep `●`** (the summary line and the short rail), since they add up all the
  reasons.
- The reason comes from `PaneInfo.activity` and `pr_status`. No protocol, daemon, config
  or theme changes.

## Consequences

- Agents without hooks don't say why they wait, so they always show `●`.
- An agent with pull request trouble no longer looks like a waiting one.
- `⇡` must exist in the terminal font.
