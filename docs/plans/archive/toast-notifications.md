Status: done 2026-12-17
# Toast notifications
**Goal:** Small rounded boxes stacked top-right that show messages and agent events, then expire. They replace the status-line flash.   **ADR:** new `docs/decisions/0073-toasts.md` (written last)

## Decisions
- Toasts replace `flash`: `set_flash` stays as the one entry point and now pushes an Info toast. That keeps ~40 call sites and the `a.flash()` test assertions unchanged.
- `App::flash()` stays and returns the newest Info toast's text, so existing app tests keep passing.
- Events: an agent you aren't focused on starts waiting, exits ✓, or exits ✗. PR trouble already flashes, so it becomes a toast too, tied to its pane. Desktop notify behavior is unchanged.
- Kinds: `Info | Waiting | Done | Failed | Warn`. Border and glyph use `theme.accent / waiting / ok / error / warn`. Background is `theme.base`.
- Stack: newest on top, at most 3. A new toast for a pane that already has one replaces it. Each toast lives `FLASH_FOR` (4s) on the wall clock.
- Placement: top-right of `areas.main` (so below the workspace bar), 3 rows each, width = text + 4, capped at half of `main`. Drawn last in `view::draw`, above overlays.
- Fade: in the last ~0.5s the border fades toward `base` via `theme.tint`. Without `animations`, or in themes that can't be blended, toasts just disappear.
- Click: left-clicking a toast with a pane runs `show(pane)` and dismisses it. Clicking an Info toast only dismisses it. Clicks only hit toasts in `Mode::Normal`.
- New module `toast.rs` holds the model: pure, no drawing, unit-tested with fake `Instant`s.

## Assumptions
- No config key: toasts are always on. Agent toasts follow the existing "skip the focused pane" rule in `update()`.
- ⚠ Toasts can cover the top-right of the focused pane's output for up to 4s. Clicking one dismisses it.
- ⚠ A flash shown while an overlay is open (e.g. "theme: x") now draws on top of that overlay rather than in the status line.
- Exit toast text: `"{name} finished"` / `"{name} failed (exit {code})"`.

## Touches
- `crates/octo-tui/src/toast.rs` (new), `crates/octo-tui/src/lib.rs` (mod)
- `crates/octo-tui/src/app.rs` (flash → toasts, `update()`, `tick()`, `on_mouse`)
- `crates/octo-tui/src/status.rs` (drop the flash segment)
- `crates/octo-tui/src/view.rs` (`toast_areas`, `draw_toasts`, `Target::Toast`, `hit`)
- `docs/decisions/0073-toasts.md` (new), `docs/agents.md` if it mentions the flash

## Risks
- The status line's width math (`status.rs:536`) and context suppression (`:467`, `:486`) depend on the flash. Removing them changes the `status_flash_replaces_the_context` and `powerline_flash_stays_plain` tests on purpose.
- `hit()` must check toasts before panes. Otherwise a click on a toast falls through to `Target::Term` and reaches the agent.
- Wide characters in agent names: use `view::width`/`truncate`, not `len()`.
