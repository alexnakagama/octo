# ADR 0033: Slim sidebar

Status: Accepted
Date: 2026-12-12

Amends [ADR 0032](0032-grouped-sidebar.md): the sidebar now has a narrow form.

## Context

Hiding the sidebar, by hand or because the terminal was narrow, also hid which
agents needed the user. Only the totals in the status line were left.

## Decision

- Prefix `s` switches between the full sidebar and a 5-column rail. There is no
  hidden state. The sidebar starts full.
- Under 70 columns the rail is used whatever `s` says; under 45 (rail + 40)
  neither is drawn.
- `Areas::rail` is separate from `Areas::sidebar` and never set along with it, so
  renaming falls back to the dialog as it did without a sidebar.
- Grouped order: per group, its count in the group's color, then one row per
  agent with the focus or on-screen mark and the state glyph. The blank rows
  between groups go first when height is short.
- Flat order (`"created"`): the total, then the agents in creation order, so the
  rail matches `n`/`p`.
- If the agents still don't fit, both orders draw only one glyph and count per
  non-empty group.
- Clicking or right-clicking an agent in the rail does what it does in the
  sidebar. Counts aren't clickable.
- The rail covers the current workspace, like the sidebar.

No new theme roles, config keys, dependencies or protocol fields.

## Consequences

- Terminals of 45–69 columns lose 5 columns of agent output.
- Zoom still shows the rail.
- The rail has no names and no PR state: an agent listed under NEEDS YOU for PR
  trouble shows the glyph of its own state.
- When only the group counts fit, the focused agent isn't marked and agents
  can't be clicked.
- Counts over 99 are drawn as `99`.
