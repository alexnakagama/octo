# ADR 0023: Welcome screen and dialogs

Status: Accepted, amended by [ADR 0034](0034-new-agent-dialog.md) (the agent list is now a form),
[ADR 0035](0035-status-line-and-logo.md) (the logo has a gradient and moves) and
[ADR 0082](0082-welcome-launchpad.md) (info and problem rows; blank lines go first when rows
run out)
Date: 2026-12-11

Builds on the color roles of [ADR 0019](0019-themes.md). Changes the empty screen,
the confirmations and the overlays that [ADR 0021](0021-ui-polish.md) left as they
were.

## Context

The empty screen was two lines of text, and only when the whole session had no
panes: an empty workspace next to a busy one was blank. Merge, discard, close and
quit asked `y/n` on the status line, where the question was easy to miss. Centered
overlays sat on fully colored panes and did not stand out.

## Options considered

For the welcome screen:

- A new mode: it would repeat the spawn keys. Rejected.
- A way of drawing `Spawn` and `Normal` when the workspace has no panes (chosen).

For dimming the background:

- `Modifier::DIM`: terminals render it inconsistently. Rejected.
- Blending colors toward the base: the default theme uses `Reset`, which can't be
  blended. Rejected.
- Replacing the foreground with `theme.muted` (chosen).

## Decision

Welcome screen:

- It shows per workspace, whenever the current one has no panes.
- It draws an ASCII logo, the tagline `many arms, one terminal`, then either the
  agent list with the worktree setting and its keys (`Spawn`), or how to open the
  list (`Normal`). Without agent profiles it says so.
- The agent list is part of the screen, not a popup. Spawn keys are unchanged.
- Unprefixed Enter opens the list in `Normal`, so Esc is not a dead end. Other
  unprefixed keys still do nothing.
- When rows run out the logo goes first (also when the screen is too narrow), then
  the tagline. On a tiny screen the list keeps its rows before the heading and the
  key hints.

Confirm dialog:

- A centered box: a title, what it affects, the consequence, then `y <verb>` and
  `esc cancel`. Keys are unchanged: `y` confirms, anything else cancels.
- Merge and discard name the branch, with `+I −D` when the changes are known. A
  working agent adds a warning line.
- Border color: merge `accent`, close agent `warn`, discard, close workspace and
  quit `error`.
- Long names keep their start and long branches their end. When the dialog is cut
  short, the keys keep its last row.
- The status line shows `y <verb>  esc cancel` instead of the question.

Fading:

- Behind Confirm, Spawn (over panes), SplitPick, Overview and Navigator, every
  cell above the status line gets the `muted` foreground and loses bold.
  Backgrounds and symbols are kept.
- Not behind Prefix, Menu or ThemePick: they sit beside what they act on, and the
  theme preview needs true colors.

No new theme roles, config keys, dependencies or protocol fields.

## Consequences

- Faded text on an `accent` background, such as the current workspace tab, has low
  contrast in the presets (ratio 1.2-1.8, computed from the escape codes). Accepted
  for now.
- Between choosing an agent and its pane appearing, the welcome screen is still up,
  so Enter opens the list again. It does not start a second agent by itself.
- The agent list and the dialog buttons can't be clicked, as in
  [ADR 0014](0014-mouse-support.md).
- The logo is static (changed by ADR 0035).
