Status: done 2026-12-13
# Help screen
**Goal:** Prefix `?` (also in the palette) opens a scrollable overlay listing every key, grouped by area and drawn as keycaps, with the version and theme in its footer.
**ADR:** to write: `docs/decisions/0045-help-screen.md` (task 7)

## Decisions
- `Command::Help`, key `?`, in the "View & session" group of `commands::GROUPS`. The prefix menu, the palette and `from_key` pick it up with no extra wiring.
- The content is built in a new `help.rs`. The prefix part comes from `GROUPS` (the single source, so it can't drift), and other sections come from small static tables: Normal, Scroll, Diff, Overview, Review and Mouse.
- `Mode::Help { scroll: usize }`. `Mode` is `Copy`, so the scroll lives in the mode and needs no `App` field.
- Keys use `PrPreview`'s set: `Esc`/`q`/`?` close; `j`/`k`, `PageUp`/`PageDown`, `g`/`G` scroll. A click outside closes it and the wheel scrolls.
- Layout: centered `overlay_block` up to 96x(screen−1). Two columns of sections when the inner width is ≥ 72, else one. The background fades (`fades_background`).
- Keycaps: each key is a chip with `surface_focused` bg and `text` bold fg, padded by one space. Labels are `muted`. This is the start of the planned UI kit, but only a local helper here.
- Footer: `octo <CARGO_PKG_VERSION> · theme <name>`. The name is found by matching `saved_theme` against `Theme::presets()`, else `custom`. If `Welcome.server_version` differs, append `· server <v>`.
- Status-line badge `HELP` (typing style); hint `j/k scroll  esc close`.
- Client-only: no protocol, config or daemon change.

## Assumptions
- Non-prefix sections (Normal, Scroll, Diff, Overview, Review) are hand-written tables. ⚠ They can drift from the handlers; mitigated by a review checklist in the ADR, not by a test.
- The prefix is shown with `Prefix`'s `Display` (`app.rs:109`), e.g. `^B`.
- `?` isn't bound anywhere in the TUI (checked: no `Char('?')` in the crate).

## Touches
- `crates/octo-tui/src/commands.rs` (modify), `help.rs` (new), `lib.rs` (mod decl), `app.rs` (Mode, keys, mouse, server_version), `view.rs` (draw, hit, fade), `status.rs` (badge + hint), `README.md`, `docs/decisions/0045-help-screen.md` (new)

## Risks
- `app.rs` and `view.rs` are 5–7k lines; edit only at the cited ranges.
- Adding a `Mode` variant breaks exhaustive matches (`on_key`, `mode_badge`, possibly others). The compiler lists them; they're all in tasks 3–5.
- Height: about 70 rows of content won't fit small terminals, so scrolling is required and must clamp to the content height measured at draw time.
