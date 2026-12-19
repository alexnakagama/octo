# ADR 0035: Status line and living logo

Status: Accepted, amended by [ADR 0082](0082-welcome-launchpad.md) (the logo blinks, and
`animations = false` stills it)
Date: 2026-12-12

Amends [ADR 0023](0023-welcome-and-dialogs.md) (the logo is no longer static).
Builds on the color roles of [ADR 0019](0019-themes.md).

## Context

The status line had a badge in only some modes, and in `Normal` it showed just the
prefix hint and a total of agents, which said nothing about what they were doing.
The welcome screen's octopus was a flat, still drawing.

## Decision

**Status line.** `badge · context or key hints · flash` on the left, agent counts
and the menu hint pinned right.

- Every mode has a badge. Its color says how much to care: `NORMAL` is quiet
  (`surface_focused`/`text`), choosers and typing are `accent`, `SCROLL` and `DIFF`
  are `warn`, `CONFIRM` is `error`.
- Prompts keep only the label in the badge; the input follows as plain text, cut
  from the front. The pull request title also says `commits and pushes everything`,
  when there is room for it.
- In `Normal` the context is the workspace name (only while the workspace bar is
  hidden) and `⎇ branch` of the focused agent. A flash replaces it.

**Counts.** They cover every workspace, and each agent is counted once. `waiting`
is `needs_attention()` (and the `Waiting` state), so PR trouble counts there and the
number matches `Ctrl-B a`; `Starting` counts as working. Waiting keeps its filled
badge; working, idle and exited are a state-colored glyph and muted text. Working
uses the spinner. Exited has one mark for all: `✗` if any agent failed, else `✓`.
Zeros are left out, and the `N agents` total is gone.

**Narrow screens.** The left always wins. The right side takes the first form that
fits: words (`⠹ 2 working`), glyphs (`⠹ 2`), only the waiting badge, nothing. Each
is tried with `<prefix> menu` and then without it; the hint shows in `Normal` only.

**Logo.**

- A diagonal gradient. Themes whose `accent`, `waiting` and `error` are RGB blend
  through those three; the default theme's named colors can't be blended, so it
  gets a fixed 256-color coral-to-violet ramp.
- The tentacles wave through three ASCII poses, played 0-1-0-2, 400 ms each, from
  `App::frame`. The head and the name don't move.

The status line lives in `octo-tui/src/status.rs` and the logo in
`octo-tui/src/logo.rs`. No new theme roles, config keys, dependencies or protocol
fields.

## Consequences

- Since the left wins, a long flash, branch or row of key hints can hide the counts,
  the waiting badge included. The new agent hints at 80 columns are one such case.
- The wave runs whenever the logo is visible, with no off switch, like the spinner.
- The ramp is tuned for dark backgrounds and is paler on a light terminal.
- `⎇` is missing from some fonts; the branch name next to it still reads.
- The branch is also still in the pane header.
- The counts can't be clicked.
