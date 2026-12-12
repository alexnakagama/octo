# ADR 0026: Live agent cards in the overview

Status: Accepted
Date: 2026-12-12
Amends: [ADR 0013](0013-attention-queue.md), [ADR 0014](0014-mouse-support.md),
[ADR 0016](0016-activity-detail.md)
Amended by: [ADR 0029](0029-overview-reply.md)

## Context

The overview (prefix `o`) showed one text row per agent. To see what an agent was
printing you had to focus it, one at a time. The TUI already keeps every pane's
screen in a `PaneMirror`, so showing them needs nothing from the daemon.

## Options considered

- Resize each pane to its card, so the agent lays out for that size: every agent
  would redraw each time the overview opened or closed. Rejected.
- Scale the screen down: text in a terminal can't be made smaller. Rejected.
- Crop the screen to its last useful rows (chosen).

## Decision

**Grid.** Prefix `o` fills everything above the status line with one card per agent,
in the same order as before. Cards are at least 36x7, border included. The grid is as
square as the width allows, gets more columns if the rows don't fit, and otherwise
scrolls by whole rows to keep the selection visible. When not even one card fits, the
old list is drawn.

**Card.** The border carries the glyph and name (top left), state and age (top
right), activity, else branch, else directory (bottom left), and `+I −D` (bottom
right). The name wins when space is short. The selected card has a thick `accent`
border, a waiting one a `waiting` border.

**Preview.** The left edge and the last useful rows of the live screen, colors
included, whatever the pane's scroll position. Panes are never resized for a card.
Trailing blank rows are dropped, runs of blank rows become one, and the agent's input
box is cut off with everything below it.

**Input box.** Two rows made mostly of `─`, where the first non-blank row between
them starts (after any `│`) with `>`, `❯` or `›` and isn't a numbered choice
(`❯ 1.`), so permission prompts stay visible. Without a match nothing is cut.

**Keys and mouse.** Arrows and `h`/`j`/`k`/`l` move through the grid; the wheel moves
by rows. A click anywhere on a card, border included, focuses it. `App` holds no
rects: the run loop only tells it the column count (`overview_cols`, 0 for the list).

No protocol, config, theme or dependency change.

## Consequences

- Gains: every agent's latest output and permission prompt can be read at once.
- The input-box rule depends on each agent's UI. It was checked against the idle
  input box of Claude Code 2.1.346, which it matches. Lines Claude prints above the
  box, such as the `/effort` hint, stay in the card. It was not checked against a
  live permission prompt (only a test imitating one) or against Codex, whose input
  may stay visible.
- Cropping keeps the left edge, so long lines are cut.
- The selection follows its pane when the order changes
  ([ADR 0029](0029-overview-reply.md)), so cards can move around it.
- A pane left in scroll mode has its screen and history copied on each redraw of its
  card.
- A card takes no input of its own; `r` replies to its agent
  ([ADR 0029](0029-overview-reply.md)).
