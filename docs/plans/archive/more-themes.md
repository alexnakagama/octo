Status: done 2026-12-24
# More themes
**Goal:** Add five presets to the theme picker: `rose-pine`, `rose-pine-dawn` (light), `nord`, `kanagawa`, `everforest-dark`.   **ADR:** none new; follows [0019](../../decisions/0019-themes.md) (built-in presets) and [0020](../../decisions/0020-theme-picker.md) (picker).
## Decisions
- Presets only, appended after `gruvbox-dark` in the order above — `PRESETS` drives the picker, config parsing and error text, so no other code changes.
- The picker's drawing stays as it is: it already shows accent, working, waiting, ok and error as `●` on each preset's own background.
- `default` stays the default, so nobody's UI changes on update.
- Syntax colors are the palettes' own, blended toward white (black for dawn) until they reach 4.5:1 on every diff tint. `text_is_readable_on_tints` requires it, so don't swap the originals back in.
- `everforest-dark` text is `d6cab0`, not the official `d3c6aa`, for the same reason.
- `rose-pine-dawn` uses darker working, warn and waiting colors than the original, which are too faint on its background.
- Rosé Pine has no green: `ok` (and added lines) is its foam blue.
## Assumptions
- ⚠ Eleven rows need a 14-row terminal to show at once; below that the list scrolls, as it already can.
- No light/dark grouping or filter in the picker, and no protocol or config format change.
## Touches
- `crates/octo-tui/src/theme.rs`, `crates/octo-tui/src/view.rs` (one test) · `README.md`, `docs/agents.md`
## Risks
- Contrast is computed, but how the palettes look is not: check each by eye (task 4).
