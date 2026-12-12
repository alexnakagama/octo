Status: done 2026-12-12

# Designed diff view and `octo` theme
**Goal:** Replace raw patch text in the review view with file bars, line numbers and tinted changes; add an opt-in `octo` theme.   **ADR:** builds on [0019](../../decisions/0019-themes.md), [0024](../../decisions/0024-review-comments.md), [0037](../../decisions/0037-diff-file-panel.md); new 0040 in the last task

## Decisions
- Client only (`octo-tui`): no protocol, config key, dependency or daemon change.
- `lines`, `cursor`, `anchor`, `first_row` and `Comment.rows` stay absolute patch rows (0037). Noise rows are only left out of `visible`, so comment quotes, fingerprints and `reanchor` don't change.
- Hidden: a file's `index`, `---`, `+++`, new/deleted mode, similarity and rename rows. The bar says `new`, `deleted` or `from <old path>` instead. Mode changes, `Binary files…`, `\ No newline` and `untracked:` stay visible.
- The `diff --git` row is drawn as a full-width `surface` bar: `▾ path  +N −M`. A viewed file keeps `▸ ✓ path  +N −M`.
- One number column (user's choice): the new number, or the old one on removed rows. Layout: comment dot, number, space, sign, code. The `+`/`-` sign stays next to the code.
- A hunk row is drawn as `⋯ <section text>`, muted; the numbers replace `@@ -a,b +c,d @@`. It stays selectable.
- Tints are computed from `base` and `ok`/`error`, as `logo_color` does, so `Theme` gets no new roles: 0.12 for the row, 0.25 for changed words. By calculation, text contrast is at least 4.6 in all RGB presets.
- `default` has no RGB colors, so no tints: changed lines keep colored text. Changed words are bold in every theme, which also keeps them visible under the cursor's `selection` background.
- Changed words are what is left after the common prefix and suffix of a line pair, widened to whole words. Rejected: a diff crate or LCS, too much for a tint.
- Drawing moves from `view.rs` (5222 lines) to a new `diff.rs`, like `status.rs` and `cards.rs`.
- `octo` is opt-in (user's choice) and listed second, after `default`. Violet is `accent` and coral is `waiting`, so coral means "needs you" and isn't confused with `error` on focused items.

## Assumptions
- No syntax highlighting (user's choice), side-by-side view, horizontal scroll or wrapping. Long lines are still cut, about 5 columns earlier than today.
- ⚠ No blank row between files: it would break the one-row-per-patch-line model. The bar separates them.
- Removed and added lines are paired by position within a run; pairs with little in common get no word tint.

## Touches
- `crates/octo-tui/src/`: `theme.rs`, `review.rs`, `app.rs`, `view.rs`, `lib.rs` (modify), `diff.rs` (new)
- `README.md`, `docs/agents.md`, `docs/architecture.md`, `docs/decisions/`

## Risks
- The palette is checked for contrast only; it needs a look in a real terminal (task 8).
- Existing view tests assert raw headers; tasks 4 and 5 change them on purpose.
