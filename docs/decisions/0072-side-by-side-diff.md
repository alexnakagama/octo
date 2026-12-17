# ADR 0072: Side-by-side diff

Status: Accepted
Date: 2026-12-17

Builds on [ADR 0071](0071-diff-syntax-highlighting.md).

## Context

The review diff shows a change as removed rows followed by added rows, so comparing a
line with what it became means looking back and forth across the run.

## Decision

**Client only.** No protocol, daemon or `octo-core` change.

**Pairing in the parser.** Each run of removed rows is paired by position with the added
rows after it, the same walk that finds changed words. `Parsed.partner` maps each paired
row to the other, in both directions, including pairs too unlike for any words to be
marked. Rows past the shorter side of a run have no partner. A `\ No newline` line
doesn't break a run.

**A pair is its removed row.** Side by side, the paired added row is left out of
`DiffView.visible`, so the cursor, scrolling and folds stay row-based. Toggling moves a
cursor or range end on a hidden added row to its partner. The removed row is the
representative so that both columns stay in file order when a run has more removed rows
than added.

**Layout.** After the gutter: old number and code, a `│` in the border color, new number
and code. Context rows show on both sides, and an unpaired row leaves the other side
blank. Each side has its own row tint, and keeps word tints and syntax colors. Long
lines are cut with `…` by display width, never wrapped. File bars and hunk headers span
the full width, as does the selection.

**Comments attach to the new side.** There is no switching between sides. A selection
extends to the partners of its rows on show, so a comment on a pair quotes both lines
and is numbered by the new one. An unpaired removed row has no new line to attach to.
The gutter marks a display row when a comment covers either of its rows, and a comment
whose last row is a hidden added row is found from the pair's row.

**Auto from 120 columns.** By default a diff opens side by side when the code area, after
the file list has taken its share, is at least 120 columns wide. This is decided when
the diff opens: a resize doesn't change it, and a live refresh keeps the current state.
`w` toggles it in the diff.

**Key.** `diff_split = "auto" | "on" | "off"` in `config.toml`, default `auto`. Any other
value is a config error.

## Deviations from the plan

- The plan first had a pair represented by its added row, with the removed row hidden.
  That puts the columns out of file order when a run has more removed rows than added,
  so it was reversed (`PLAN.md` was updated to match).
- The plan expected a range selection to take in the hidden partners by itself. It
  doesn't, so `selected_rows()` extends to them explicitly.

## Consequences

- Quotes stay contiguous, so a comment on a pair can also quote rows of the run that lie
  between its removed and its added row (accepted).
- Pairing is by position, so a line inserted near the top of a run puts unrelated lines
  side by side.
- Each side gets about half the width, so more lines are cut than in the unified view,
  especially with `diff_split = "on"` in a narrow terminal.
- `w` changes only the open diff's state; it isn't saved to the config.
