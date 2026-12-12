Status: done 2026-12-11

# UI polish: headers, sidebar, split focus
**Goal:** Show what each agent is doing, for how long, and which tile has focus, without opening the overview.
**ADR:** amends [0019](../../decisions/0019-themes.md) (sidebar rows); builds on [0016](../../decisions/0016-activity-detail.md) (activity), [0018](../../decisions/0018-manual-splits.md) (splits)
## Decisions
- Sidebar entries all have the same height: two lines each if they all fit, otherwise one. Rows then don't jump when an activity or title comes and goes.
- Blank rows between entries only when two-line entries and all gaps fit (`3n-1` rows). One-line entries never have gaps.
- Second line: activity, else title, else the state word (only if line 1 doesn't already show it); time in state right-aligned.
- Header: the place (branch, else cwd) is pinned right, capped at a third of the width, and keeps its tail. Activity is what shrinks.
- Split focus is cued by the header first: `▌` in accent plus a bold name; unfocused names use `theme.tab`, not bold. Stacked splits have no divider, so a divider cue alone can't work.
- The divider next to the focused tile is an accent half block on that tile's side (`▌` when the tile is to its left, `▐` to its right). Color alone is ambiguous: with two tiles, the one divider touches both.
- No new theme roles, config keys, dependencies or protocol fields. No borders around panes.
## Assumptions
- ⚠ Losing the title line when the list is too long for two-line entries is fine; today such a list keeps titles and scrolls sooner.
- ⚠ Activity wins over the title. Hooks clear it between tools, so the line may alternate between the two.
- An unknown age (`state_since == 0`) is left blank, not `-`.
- Overlays, status line and empty screen are a later, separate plan.
## Touches
- `crates/octo-tui/src/view.rs` (modify; code and tests)
- `docs/agents.md`, `docs/decisions/0021-ui-polish.md` (new), `docs/decisions/0019-themes.md`
## Risks
- Hit-testing must keep using `sidebar_rows`; several `hit_sidebar_*` tests hard-code row numbers and change on purpose.
- Agent titles can hold wide characters. `truncate` counts chars, which would push the right-aligned age off; task 1 fixes it first.
