Status: done 2026-12-11
# Welcome screen and dialogs
**Goal:** Give the empty screen a logo and a built-in agent list, turn `y/n` status-line questions into centered dialogs, and fade the background behind centered overlays.
**ADR:** builds on [0019](../../decisions/0019-themes.md) (color roles) and [0021](../../decisions/0021-ui-polish.md) (which left these parts unchanged)
## Decisions
- The welcome screen is how `Mode::Spawn` and `Mode::Normal` draw when the current workspace has no panes. No new `Mode`; spawn keys stay the same.
- It shows per workspace, not per session: today an empty workspace is blank if another one has panes.
- On the welcome screen, Enter in `Mode::Normal` opens the agent list, so Esc isn't a dead end. All other unprefixed keys still do nothing.
- Space runs out in this order: logo first, then tagline. The agent list and its key hints stay longest.
- Confirm dialog: title, what it affects, consequence, then `y <verb>` and `esc cancel`. Keys don't change: `y` confirms, anything else cancels.
- Border color: merge `accent`, close agent `warn`, discard / close workspace / quit `error`.
- The status line keeps `y <verb>  esc cancel` while confirming, so the choice is visible even if the dialog is clipped.
- Fade by setting each cell's foreground to `theme.muted` and removing bold. `Modifier::DIM` is rendered inconsistently across terminals, and the default theme's `Reset` colors can't be blended.
- Fade behind Confirm, Spawn (over panes), SplitPick, Overview and Navigator. Not behind Prefix, Menu or ThemePick: they sit beside what they act on, and the theme preview needs true colors. The status line never fades.
- No new theme roles, config keys, dependencies or protocol fields.
## Assumptions
- ⚠ ASCII logo only, no animation; the exact art can be tuned while implementing.
- ⚠ Fading Overview and Navigator is wanted too, not only the confirm dialog.
- Clicking agent-list rows and dialog buttons stays out of scope, as in [ADR 0014](../../decisions/0014-mouse-support.md).
## Touches
- `crates/octo-tui/src/view.rs` (modify; code and tests)
- `crates/octo-tui/src/app.rs` (modify; code and tests)
- `docs/decisions/0023-welcome-and-dialogs.md` (new), `docs/architecture.md` (modify)
## Risks
- Between choosing an agent and its `PaneAdded`, the welcome screen is still up in `Mode::Normal`, so a second Enter opens the agent list again. It must not spawn a second agent by itself.
- `muted` on colored backgrounds (selected rows, agent TUIs) may be hard to read. Check every preset by hand.
