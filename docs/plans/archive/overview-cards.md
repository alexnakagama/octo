Status: done 2026-12-12
# Live agent cards in the overview
**Goal:** prefix `o` shows a grid of cards, each a live, colored crop of one agent's screen, instead of one text row per agent.
**ADR:** builds on [0013](../../decisions/0013-attention-queue.md), [0014](../../decisions/0014-mouse-support.md), [0016](../../decisions/0016-activity-detail.md); new one in task 7.

## Decisions
- TUI only: `PaneMirror` already holds every screen. No protocol, config, theme-role or dependency change.
- The grid fills everything above the status line. Order stays `App::overview_order`.
- Minimum card 36x7 including its border. Columns: `ceil(sqrt(n))`, limited by width; add columns if the rows don't fit; if they still don't, scroll by whole rows to keep the selection visible.
- If not even one minimum card fits, today's list is drawn.
- Crop, don't scale: the left edge and the last useful rows. Panes are never resized for a card, so agents don't redraw.
- "Useful" = no trailing blank rows, runs of blank rows collapsed to one, and the agent's input box cut off with everything below it.
- Input box = two rows made mostly of `─`, where the first non-blank row between them starts (after any `│`) with `>`, `❯` or `›` and is not a numbered choice (`❯ 1.`). Permission prompts are therefore kept. No match: nothing is cut.
- Card border: glyph and name top left, state and age top right, activity (else branch, else cwd) bottom left, `+I −D` bottom right. Names win over the rest when narrow.
- Border color: selected `accent` with `BorderType::Thick`; waiting `waiting`; others `border`.
- `App` stays free of rects: the run loop only tells it the column count (`overview_cols`, 1 for the list).

## Assumptions
- ⚠ Claude Code's input box is drawn between two `─` rules. Not checked against a live pane.
- Codex's input may not match and would stay visible; acceptable for v1.
- Out of scope: typing into or answering an agent from its card, filtering, card-size settings.

## Touches
- `crates/octo-tui/src/cards.rs` (new); `mirror.rs`, `widget.rs`, `view.rs`, `app.rs`, `lib.rs` there (modify)
- `docs/decisions/0026-overview-cards.md` (new), `docs/agents.md`, `docs/architecture.md`

## Risks
- The input-box rule depends on each agent's UI and can break when that changes. It must fail towards showing too much.
- The selection is an index into a live order, so a card that starts waiting can move under it. The list does this today, but it is more visible in a grid. Not changed here.
- A wide character cut at the card's right edge would overwrite the border (task 2).
