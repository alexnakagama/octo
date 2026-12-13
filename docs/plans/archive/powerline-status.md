Status: done 2026-12-13
# Powerline status line
**Goal:** With `nerd_font = true` in the config, draw the bottom status line as solid
colored segments joined by Nerd Font arrows (U+E0B0 ``, U+E0B2 ``). Off by default;
the flat style of [ADR 0035](../../decisions/0035-status-line-and-logo.md) stays as is.
**ADR:** [0041](../../decisions/0041-powerline-status-line.md)

## Decisions
- Key is `nerd_font` (bool, default false): it names what the terminal can draw, so later glyph features (file icons) reuse it.
- Status line only. The workspace bar (`view.rs:746` `draw_bar`) stays flat; it can reuse the helper later.
- Sharp arrows only, no shape setting.
- Client-only plumbing like `mouse`: `Config` → `TuiOptions` → an `App.nerd_font` field set after `App::new` (as `saved_theme` is, `lib.rs:137`), so `App::new`'s 6 callers don't change. No protocol change.
- One pure helper builds a run of segments with caps; both sides use it, and the flat path is untouched when the flag is off.
- Left: badge segment (its existing bg) → in `Normal`, a context segment (`⎇ branch`, bg `surface`) → arrow into `status_bg`. Hints, prompts, search input and the flash stay plain text after the arrow, so key hints keep their `accent` color.
- Right: `` from `status_bg` into one `surface` segment holding working/idle/exited counts, then `` into the `waiting` segment. The menu hint stays plain text to their left.
- Two adjacent segments with the same bg are joined by the thin `` in `muted`, since a solid arrow would vanish.
- Narrow screens: `right_side` keeps its `find(width <= room)` ladder; caps are counted in each form's width.

## Assumptions
- ⚠ Nerd Font glyphs are 1 column wide in `Span::width` (unicode-width treats Private Use as 1) and in common terminals. A test pins the width.
- The `default` theme works too: segment colors are named/indexed, not `Reset`, so arrows draw.

## Touches
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs` (modify)
- `crates/octo-tui/src/lib.rs`, `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/status.rs` (modify)
- `README.md`, `docs/agents.md` (modify), ADR 0041 (new)

## Risks
- Without a Nerd Font the user sees boxes. It's opt-in, and the docs say so.
- Some terminals draw the arrows a pixel short of the cell height, leaving a thin seam. Cosmetic; not fixable from octo.
