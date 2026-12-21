# ADR 0084: Sidebar mascot

Status: Superseded by [ADR 0085](0085-sidebar-summary.md)
Date: 2026-12-20

Extends [ADR 0035](0035-status-line-and-logo.md) (the living logo) and
[ADR 0082](0082-welcome-launchpad.md) (the welcome screen's big logo).

## Context

The sidebar lists agents as text rows. The state glyphs are small, and the space
under the list is empty when few agents run. The project is named after an octopus,
and the logo already shows it as a living thing.

## Decision

A small octopus is drawn at the bottom of the wide sidebar, with **one arm per
agent**, in the order of the list.

- **Pose and color both give the state**, so color alone isn't needed: idle and
  starting are curled, working sways, waiting is raised and waves, exited lies limp
  (`ok` color for code 0, `error` otherwise). An agent that `needs_attention()`
  counts as waiting, as in the sidebar's glyphs.
- **At most 8 arms**; with more agents `+N` follows the arms.
- **Lowest priority for rows.** Entries come first, then sub-agent trees, then the
  mascot, and only if all of it plus a blank row above fits in the free rows. It
  never shrinks entries, so a busy sidebar rarely shows it.
- **Wide sidebar only.** The rail has no room for it. With no agents there is no
  mascot, as the welcome screen has the big logo.
- **The head reuses the logo's gradient and blink timing**; arms use existing theme
  roles. No new theme roles.
- **`animations = false` freezes it** in the first pose of each state: no sway, wave
  or blink. Colors still show. No new config key.
- **A pure module**, `octo-tui/src/mascot.rs`, like `logo.rs`, so it is tested
  without a terminal. Plain ASCII, as some fonts lack box and arc glyphs.
- No protocol, daemon or config changes.

## Consequences

- The mascot is decoration: on a short terminal or with many agents it is hidden.
- Its size is fixed at 20 × 5 cells.
- It doesn't react to events (no pulse when an agent finishes).

## Deviations from the plan

None. As planned, `app.sidebar_order()` supplies the arms, and the check that it
lists the agents of the current workspace held.
