# ADR 0099: Custom themes

Status: Accepted
Date: 2026-12-24

Amends [ADR 0019](0019-themes.md), which rejected palettes in the config file, and
[ADR 0020](0020-theme-picker.md) (the picker).

## Context

The presets can't be adjusted: changing one color of one meant patching octo.

## Options considered

### A. A full palette in the config file
Every theme would have to set every color, and each new color role would break
existing files.

### B. A preset plus overrides (chosen)

`[[theme]]` tables were rejected: the `theme` key is already a string.

## Decision

**Option B.**

- `[themes.<name>]` starts from the preset in `extends` (default: `default`) and
  changes the colors it lists. `[themes.<name>.syntax]` does the same for the code
  colors of diffs.
- The keys are the color fields of `Theme`, and `keyword`, `string`, `comment`,
  `number`, `type` and `function` for syntax. Values are `#rrggbb`.
- `extends` takes presets only, so there are no chains or cycles.
- On a preset without syntax colors (`default`), setting one turns highlighting on;
  the others use the theme's `text`.
- An unknown key or `extends`, a bad color, an empty name or a preset's name is a
  config error that names the theme.
- Themes are told apart by name, not by colors: a custom one may equal its preset.
- The picker lists custom themes by name under a `custom` heading, and marks the
  saved theme with `✓`.
- Opening the picker reads the custom themes again, through
  `TuiOptions::load_themes`, so `octo-tui` still touches no files. The theme in use
  is recolored if it changed. On an error the old list stays and a toast says why.
- No protocol change.

## Consequences

- The color names are now part of the config format: renaming a `Theme` field must
  keep the old key working.
- Low contrast is accepted without a warning.
- A broken custom theme stops `octo` at startup, even if it isn't in use.
- A theme removed from the file stays in use until you detach; the next attach then
  fails with "unknown theme" if `theme` still names it.
- Reloading covers `[themes]` only, not a `theme` key edited by hand.
