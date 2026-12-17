# ADR 0040: A designed diff view and the `octo` theme

Status: Accepted, amended by [ADR 0071](0071-diff-syntax-highlighting.md) (syntax
highlighting, with a new dependency and config key)
Date: 2026-12-12

Builds on [ADR 0019](0019-themes.md) (themes), [ADR 0024](0024-review-comments.md)
(review comments) and [ADR 0037](0037-diff-file-panel.md) (diff file panel).

## Context

The diff view drew the patch as git wrote it: header lines that say nothing, no line
numbers, and changes marked only by the color of their text. None of the presets was
octo's own.

## Decision

**Client only.** No protocol, daemon, config key or dependency change. Drawing moves
from `view.rs` to `diff.rs`, like `status.rs` and `cards.rs`.

**Rows stay absolute.** As in 0037, the cursor, the range and `Comment.rows` index the
patch. Header noise is only left out of `DiffView.visible`, so comment quotes,
fingerprints and re-anchoring are unchanged. Hidden: a file's `index`, `---`, `+++`,
new or deleted mode, similarity and rename rows. Mode changes, `Binary files…`,
`\ No newline` and `untracked:` rows stay.

**File bars.** The `diff --git` row is a full-width bar, `▾ path  +N −M`, which says
`new`, `deleted` or `from <old path>` in place of the hidden rows. When the path
doesn't fit, it is cut and the counts stay.

**One number column:** the new number, or the old one on removed rows. A hunk row is
`⋯ <section>`, since the numbers replace `@@ -a,b +c,d @@`. It stays selectable.

**Computed tints.** Changed rows and words are tinted by blending `base` toward `ok`
or `error` (0.12 and 0.25), so `Theme` gets no new roles. `text` has a contrast of at
least 4.5 on them in every RGB preset, which a test checks. `default` has no RGB
colors, so its changed lines keep colored text. Changed words are bold in every theme,
which also keeps them visible under the cursor's `selection` background.

**Changed words** are what is left of a removed and an added line, paired by position,
after their common start and end, widened to whole words. Lines with under a third in
common get none. Rejected: a diff crate or an LCS, too much for a tint.

**The `octo` theme** is opt-in, listed second, after `default`. Violet is `accent` and
coral is `waiting`, so coral means "needs you" and isn't confused with `error` on
focused items.

## Deviations from the plan

None.

## Consequences

- No syntax highlighting, side-by-side view, horizontal scroll or wrapping. Long lines
  are still cut, now a few columns earlier.
- No blank row between files, which would break the one row per patch line; the bar
  separates them.
- Position pairing can mark unrelated lines, or none, when lines are inserted in the
  middle of a run.
- The exact old and new line numbers of a hunk are no longer both on screen.
