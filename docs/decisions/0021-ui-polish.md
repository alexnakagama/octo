# ADR 0021: Headers, sidebar and split focus

Status: Accepted, amended by [ADR 0032](0032-grouped-sidebar.md) (row heights) and
[ADR 0074](0074-diff-bar.md) (changes in the pane header)
Date: 2026-12-11

Amends the sidebar rows of [ADR 0019](0019-themes.md). Builds on activity detail
([ADR 0016](0016-activity-detail.md)) and manual splits
([ADR 0018](0018-manual-splits.md)).

## Context

Seeing what each agent was doing, and for how long, needed the overview. Which split
tile had focus was hard to tell, and a long activity pushed the branch off the pane
header.

## Options considered

- Borders around panes: they cost rows and columns of agent output. Rejected.
- Coloring the divider to show focus: with two tiles the one divider touches both,
  and stacked splits have no divider. Not enough on its own.
- Cue focus in the header first, and mark the side of the divider (chosen).

## Decision

Sidebar:

- All entries have the same height, so rows don't jump when an activity or title
  comes and goes. For `n` agents: two lines and a blank row between entries if
  `3n-1` rows fit, else two lines without gaps if `2n` fit, else one line.
- Line 2 is the activity, else the title, else the state word unless line 1 already
  shows it (`waiting`, `exited`). The time in that state is right-aligned and kept;
  the text shrinks. A permission prompt uses the `waiting` color.

Pane header:

- It adds the time in the state.
- The place (branch, else cwd) is pinned right, takes at most a third of the width
  and keeps its end. It is dropped if it would touch the state, age or exit code.
  The activity gets what is left.

Split focus:

- The focused header starts with an accent `▌` and has a bold name. Other names are
  not bold and use the `tab` color.
- The divider next to the focused tile is an accent half block on that tile's side
  (`▌` or `▐`), only on the rows the tile covers.

Text is measured in terminal columns, so wide characters don't push the
right-aligned age out of place. An unknown age is left blank.

No new theme roles, config keys, dependencies or protocol fields.

## Consequences

- A list too long for two-line entries shows no titles or activities.
- Hooks clear the activity between tools, so line 2 may alternate between the
  activity and the title.
- Overlays, the status line and the empty screen are unchanged.
