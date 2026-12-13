# ADR 0041: Powerline status line

Status: Accepted
Date: 2026-12-13

Amends [ADR 0035](0035-status-line-and-logo.md), which remains the default style.

## Context

The status line marks only the mode badge and the waiting count with a background.
The powerline style, solid segments joined by arrows, separates the rest too, but
the arrows are Nerd Font glyphs that not every terminal can draw.

## Decision

**Key.** `nerd_font` in `config.toml`, off by default. It names what the terminal
can draw rather than a style, so later glyphs (file icons) can reuse it. It is
client-only: `Config` → `TuiOptions` → `App.nerd_font`, with no protocol change.

**Scope.** The status line only; the workspace bar stays flat. Arrows are sharp
(U+E0B0, U+E0B2), with no shape setting.

**Left.** The badge is a segment on its own color. In `Normal` the context (workspace
and branch) is a second one on `surface`, left out when there is nothing to say.
Key hints, prompts, search input and the flash stay plain text after the last
arrow, so keys keep their `accent` color.

**Right.** The working, idle and exited counts share one `surface` segment and the
waiting count has its own on `waiting`. The menu hint stays plain text to their
left, without the `·` separator.

**Joins.** A left-pointing arrow takes the color of the segment it opens. Two
neighbors of the same color get a thin arrow (U+E0B1, U+E0B3) in `muted`, since a
solid one would not show.

**Width.** Arrows and padding count toward each form of ADR 0035's narrow-screen
ladder. The badge's arrow also takes a column from the context, prompts, search and
diff text, and the diff view reserves one for the arrow before the waiting count.

One helper in `octo-tui/src/status.rs` builds both sides. No new theme roles or
dependencies.

## Consequences

- Without a Nerd Font, turning the key on shows boxes.
- Widths assume the arrows take one column, as `unicode-width` counts them and
  common terminals draw them.
- Some terminals draw the arrows a pixel short of the cell height, leaving a thin
  seam that octo cannot fix.
- Segment colors are named or indexed in every theme, so arrows also draw in
  `default`.
- There are now two layouts of the status line to keep working.
