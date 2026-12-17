Status: done 2026-12-17
# Side-by-side diff
**Goal:** In the review diff, show changed code as two columns (old | new), keeping the existing word highlights and syntax colors on both sides. `w` toggles it; `diff_split` sets the default.   **ADR:** builds on `docs/decisions/0071-diff-syntax-highlighting.md`

## Decisions
- **Pairing in the parser:** a new `Parsed.partner: HashMap<usize, usize>` (both directions), filled by the run pairing `words()` already does. Rows past the shorter side of a run get no partner.
- **Navigation stays row-based:** in split mode, `shown_rows()` leaves out each partnered *added* row. The pair is represented by its removed row, which keeps both columns in file order when a run has more removed rows than added; so the cursor, offset, folds and comments run on `visible` unchanged.
- **Comments attach to the new side** (user decision). There's no side switching.
- **Layout per display row:** gutter | old (number + code) | `│` in `theme.border` | new (number + code). Context rows show on both sides; an unpaired removed or added row leaves the other side blank. Hunk headers and file bars span the full width, as now.
- **Long lines are truncated with `…`** by display width (`view::truncate`), never wrapped (user decision).
- **Default `auto`:** split when the diff area is at least 120 columns wide. The choice is made when the diff first opens; a live refresh of the same pane keeps the current `split` state.
- **Config:** `diff_split = "auto" | "on" | "off"`, default `auto`, wired like `diff_highlight`. No protocol change, and `octo-core` isn't touched.

## Assumptions
- `w` is unused in `on_key_diff` (it currently binds j k g G / n N q c x v f s R).
- ⚠ A comment on a pair must include both sides: in split mode `selected_rows()` extends the selection to the partners of the selected rows. Quotes stay contiguous, so one can also take in rows of the run that lie between the two (user accepted).
- The selection highlight covers the whole display row (both halves).

## Touches
- `crates/octo-tui/src/review.rs` (modify): `Parsed.partner`
- `crates/octo-tui/src/app.rs` (modify): `DiffView.split`, `shown_rows`, `set_split`, `open_diff`, `on_key_diff`, `App.diff_split`
- `crates/octo-tui/src/diff.rs` (modify): `draw_split`
- `crates/octo-tui/src/help.rs`, `crates/octo-tui/src/lib.rs` (modify)
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs` (modify)
- `docs/decisions/0072-side-by-side-diff.md` (new)

## Risks
- Cursor mapping on toggle: if the cursor or anchor sits on an added row that becomes hidden, move it to that row's partner, or `visible_index` falls back to the wrong row.
- Narrow terminals: with the file panel open (`diff_areas`), the code area can drop below the threshold; auto must measure the code area, not the whole terminal.
- Tabs and wide characters in the half-width cut: `printable()` must run before the width check.
