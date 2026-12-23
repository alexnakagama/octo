# ADR 0068: State-change pulse and context gauge

Status: Accepted, amended by [ADR 0096](0096-thin-context-gauge.md) (how the gauge looks)
Date: 2026-12-17

## Context

A state change swaps one glyph, which is easy to miss with several agents on screen. And
context use ([ADR 0067](0067-token-usage.md)) is a percentage that has to be read; how
full a window is reads faster as a bar.

## Decision

**Both are client only.** Everything is in `octo-tui`, plus the `animations` config key.
The protocol and the daemon don't change.

**A state change glows for 12 ticks (about 1.2 s).** `App::update` stores the kind of
change and the frame it happened on in `PaneEntry.pulse`, for the focused pane too. A full
pane list or an added pane never starts one, so attaching doesn't light up every row. The
kind is stored rather than a color, so a theme change during a pulse still works.

| Change | Color |
|---|---|
| to waiting | `waiting` |
| working or starting to idle; exited with code 0 or no code | `ok` |
| exited with another code | `error` |

The color is blended into the background of the sidebar entry, the rail glyph and the pane
header, fading from 35% to nothing. An overview card's border takes the color and goes
thick, except on the selected card, which keeps the accent. In a theme whose colors can't
be blended (`default`), the state glyph blinks in reverse video instead. It is timed with
the existing 100 ms tick; there is no new timer. `animations = false` turns it off.

**Context use is a 5-cell bar before the usage text:** `▰▰▰▰▱ 62% · 120k`. Cells fill by
rounding up, and are `ok` below 80%, `warn` from 80% and `error` from 95%. With less room
the tokens go first, then the bar, then the percentage. Without a known window there is no
bar.

**It is drawn in the sidebar and on overview cards.** In the sidebar it takes the place of
the plain usage text. On a card it goes on the bottom border, after the changes and the
pull request, and gets only the room they leave.

## Consequences

- The bar costs 6 columns of the sidebar's second line, so the activity or status text is
  truncated earlier than with ADR 0067.
- A state that flips back and forth pulses on every qualifying change.
- `▰` and `▱` must exist in the terminal font.
- This supersedes ADR 0067 on two points: usage is now also in the overview, and the
  sidebar text starts with the bar.
