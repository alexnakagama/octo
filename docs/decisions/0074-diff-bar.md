# ADR 0074: Diff bar in tile headers

Status: Accepted
Date: 2026-12-17

Amends the pane header of [ADR 0021](0021-ui-polish.md).

## Context

How much an agent had changed showed only in the sidebar and the overview cards. In
a tile you had to open one of them to see the size of its work.

## Decision

The tile header shows the change stats after the state label (and exit code), before
the todo, sub-agent and queue badges and the activity:
`name · working · +12 −3 ▰▰▰▰▰ · 3/5 · …`.

- The format matches the cards: ` +N` in `ok`, ` −M` in `error`.
- The bar has 5 `▰` blocks: `ok` for the share of added lines, `error` for removed.
  When both counts are non-zero each side gets at least one block (green is
  clamped to 1..=4). The bar is always 5 wide; the counts carry the size.
- Narrow headers: the place stays pinned first. Then the changes take room before
  the other badges. If the full form doesn't fit the bar is dropped and the counts
  stay; if the counts don't fit either, the changes are dropped. The activity still
  shrinks first.
- Hidden when `changes` is `None` or both counts are 0.
- TUI only: `PaneInfo.changes` is already sent, so there is no protocol change.
  The sidebar and cards are unchanged.

## Consequences

- A header with changes leaves less room for the activity text.
- Deviation from the plan: the sidebar test
  `sidebar_shows_change_stats_only_when_they_fit` now looks only at the sidebar
  columns, since the tile header shows the stats too. Existing `header_*` tests
  that use a worktree now expect the changes.
