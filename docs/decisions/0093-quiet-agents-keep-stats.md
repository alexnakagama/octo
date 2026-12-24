# ADR 0093: Quiet agents keep their stats

Status: Superseded by [ADR 0098](0098-equal-sidebar-entries.md), which keeps the context
percentage on one-line entries
Date: 2026-12-23

Amends [ADR 0032](0032-grouped-sidebar.md): an entry's height also depends on the focus.

## Context

In the grouped sidebar a QUIET entry had one line, and the context gauge and todo
progress are on the second. The first key typed to an agent that finished its turn
makes it idle, so while the user wrote the next prompt its entry moved to QUIET and
those stats disappeared. They came back up to 3 s after the prompt was sent. That is
when they matter: a nearly full context is a reason to start a new conversation.

## Decision

- **The focused agent keeps its lines in QUIET**: 3 with a branch, otherwise 2, as in
  NEEDS YOU.
- **Other one-line entries end with the context percentage**, in the gauge's warning
  colors. Its room is taken from the badges, then from the name. An agent whose
  percentage isn't known shows nothing there.
- **Expanding never shrinks the others.** When height is short, the blank rows between
  groups go first, then the focused quiet agent's extra lines, then every entry takes
  one line.

The rules for groups and the 3 s hold are unchanged. No new theme roles, config keys
or protocol fields.

## Consequences

- Focusing a quiet agent moves the rows below it by 1 or 2.
- A focused quiet agent with nothing to report, such as a shell, has a blank line.
- An agent still moves between groups while the user types to it.
- The flat list (`"created"`) is unchanged: its entries have two lines in any state,
  and when they shrink to one for lack of height they show no percentage.
