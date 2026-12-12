# ADR 0018: Manual splits

Status: Accepted, amended by [ADR 0034](0034-new-agent-dialog.md) ("new" rows open a form)
Date: 2026-12-11

Supersedes the automatic grid of [ADR 0011](0011-tiled-layouts.md). Per-pane
sizing from ADR 0011 (`ClientMsg::Resize { default, panes }`) is unchanged.

## Context

The automatic grid showed up to `max_tiles` consecutive agents at once, whether or not
the user wanted them side by side. The user wants one agent full-size by default, with
every agent of the workspace in the sidebar, and a split only when they ask for it.

## Options considered

### A. Keep the grid and add a "one pane" mode
Still two models to explain, and the grid decides which agents are shown. Rejected.

### B. Tabs
Out of scope: they don't show two agents at once.

### C. Manual splits (chosen)
A binary split tree the user builds.

## Decision

**Option C.**

- A layout is a binary tree (`split.rs`, pure) whose leaves are `PaneId`s. An agent is
  in at most one leaf, because its PTY has one size. Ratios are percents, clamped
  10–90.
- `App.focused` is always a leaf of the tree; no tree means no focus. Every focus
  change goes through `App::show(id)`: a visible agent gets focus, a hidden one
  replaces the focused leaf (and keeps running).
- Prefix `|` (right) and `-` (down) open a picker with the workspace's hidden agents,
  then "new <profile>" rows. Esc leaves the layout untouched. A spawn started from the
  picker is placed when `Spawned` arrives; if the target leaf is gone by then, it is
  a plain `show`, and an error clears the pending split.
- Prefix `0` removes the focused split; the agent keeps running. Closing an agent
  (`x`) collapses its split. Saved trees of other workspaces are pruned too.
- Prefix arrows move focus between splits and Shift+arrows resize by 5%. With one
  leaf, plain arrows keep their next/previous meaning.
- Mouse: drag the divider between side-by-side splits. Stacked splits have no divider
  and resize by keyboard only, because clicking a focused header toggles zoom. An
  active drag is handled before wheel/passthrough, so a program using the mouse never
  gets it.
- `z` shows only the focused leaf; splitting turns zoom off. If any leaf would be
  under 20×4, only the focused one is drawn and the tree is kept.
- The tree is client-only, remembered per workspace next to focus and zoom. No
  protocol or daemon change (`PROTOCOL_VERSION` stays).
- `layout` and `max_tiles` are still accepted in the config file but ignored and no
  longer validated, since unknown keys stop octo from starting.

## Consequences

- Splits reset on detach. Keeping them needs daemon state and a protocol change.
- Swapping agents in a split resizes them, so each sends a full snapshot.
- The zoomed start option is gone: one agent full-size is now the default.
- With several clients attached, the last resize wins per pane (as in ADR 0011).
