Status: done 2026-12-12
# Status line and living logo
**Goal:** The status line gets a mode badge, context and live agent counts in every mode; the welcome octopus gets a color gradient and slowly waving tentacles.
**ADR:** new 0035; amends [0023](../../decisions/0023-welcome-and-dialogs.md) ("The logo is static")
## Decisions
- Line layout: `badge · context or key hints · flash` on the left, `counts · prefix menu` pinned right. The left always wins; the right shrinks, then goes.
- Every mode has a badge, so they read as one family. Color says how much to care: `NORMAL` quiet (`surface_focused`/`text`), choosers and typing `accent`, `SCROLL`/`DIFF` `warn`, `CONFIRM` `error`.
- Normal context: workspace name (only while the workspace bar is hidden, which already shows it), then `⎇ branch` of the focused agent. A flash replaces it.
- Counts cover every workspace, as today's total does. Each agent is counted once; `waiting` stays `needs_attention()`, so PR trouble counts there and the number matches `Ctrl-B a`.
- Waiting keeps its filled badge; the other counts are a state-colored glyph plus muted text. Zeros are left out. Working uses the spinner.
- The status code moves to its own `status.rs` first, unchanged: `view.rs` is 4858 lines.
- Gradient: themes with RGB colors blend `accent → waiting → error`. The default theme's named colors can't be blended, so it gets a fixed 256-color coral-to-violet ramp.
- Wave: 3 ASCII poses of the tentacle rows, played 0-1-0-2, 400 ms each, from `App::frame`. The head and name don't move.
- No new theme roles, config keys, dependencies or protocol fields.
## Assumptions
- ⚠ The `N agents` total goes away; the counts add up to it.
- ⚠ The wave runs as long as the logo is visible, with no off switch (the spinner has none either).
- The branch also stays in the pane header, where it is cut to a third of the width.
- Out of scope: clickable counts, the `octo` theme, Nerd Font/powerline separators, blinking eyes.
## Touches
- `crates/octo-tui/src/status.rs`, `crates/octo-tui/src/logo.rs`, `docs/decisions/0035-status-line-and-logo.md` (new)
- `crates/octo-tui/src/{view,app,theme,lib}.rs`, `docs/architecture.md`, `docs/decisions/0023-welcome-and-dialogs.md` (modify)
## Risks
- At 80 columns the new agent hints take 71; a badge over 9 columns cuts off `esc cancel` (tested by `welcome_lists_agents`). Hence ` NEW `.
- `⎇` is missing from some fonts; the branch name next to it still reads.
- The fixed ramp is tuned for dark backgrounds; it is paler on a light terminal with the default theme.
