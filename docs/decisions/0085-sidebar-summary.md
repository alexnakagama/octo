# ADR 0085: Sidebar summary line

Status: Accepted
Date: 2026-12-20

Supersedes [ADR 0084](0084-sidebar-mascot.md).

## Context

The sidebar mascot (an octopus, then an equalizer, then a sea with buoys) never
read well: a few characters of ASCII art look odd, and the bars looked like a
chart that measured something. The agents' states are already in the list.

## Decision

Replace the mascot with **one line of text** at the bottom of the wide sidebar:
how many agents are in each state, each count after a dot in the state's color,
for example `● 1 waiting  ● 2 working  ● 3 idle`.

- **Kinds**, in this order: waiting, working, idle (starting too), done (exited
  with code 0), failed. An agent that `needs_attention()` counts as waiting, as in
  the sidebar's glyphs. Kinds with no agents are left out.
- **It fits the width.** The first kinds that fit keep their labels and the rest are
  only counts (`● 1 waiting  ● 1  ● 1`); if the counts don't fit either, the last
  kinds are left out. What needs the user is never the first thing dropped.
- **Same placement rules as the mascot:** lowest priority for rows (entries, then
  sub-agent trees, then this), needs its row plus a blank row above, wide sidebar
  only, nothing with no agents.
- **No animation**, so `animations = false` changes nothing. Existing theme roles
  only. A pure module, `octo-tui/src/summary.rs`, tested without a terminal.
- No protocol, daemon or config changes.

## Consequences

- It repeats what the list shows, but in one glance and without scrolling.
- It is 1 row high, so it fits on much shorter terminals than the mascot did.
- The `mascot` module and its tests are gone.
