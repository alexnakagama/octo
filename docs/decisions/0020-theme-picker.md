# ADR 0020: Live theme picker

Status: Accepted, amended by [ADR 0092](0092-sidebar-resize.md) (`sidebar_width` is
written back too) and [ADR 0099](0099-custom-themes.md) (custom themes)
Date: 2026-12-11

Builds on [ADR 0019](0019-themes.md) (themes) and [0009](0009-config-file.md) (config
file). It replaces two of their statements: there is now a live picker, and the config
file is no longer only read.

## Context

Trying a theme meant editing `config.toml`, detaching and attaching again. A picker
that previews each preset on the running UI needs a way to keep the choice, and until
now octo never wrote the file the user edits.

## Options considered

### A. Picker that only lasts for the client's run
No file writes, but the choice is lost at the next attach.

### B. Save the choice in a separate state file
The config file stays untouched, but `theme` would then have two sources, and editing
it could appear to do nothing.

### C. Write `theme` back to `config.toml` (chosen)

For the write itself, editing the line by hand was rejected: it breaks on multi-line
strings and tables. `toml_edit` keeps comments and formatting.

## Decision

**Option C.**

- Prefix `t` opens the list on the theme in use. ↑/↓ (or `j`/`k`, or the wheel)
  preview, Enter or a click applies, and Esc, `q`, `t` or a click outside cancels.
- The preview is derived, never stored: `App::theme()` returns the selected preset
  while the picker is open and `saved_theme` otherwise, so any path that leaves the
  picker undoes it.
- octo writes `config.toml` only for the `theme` key, and only when the user applies a
  theme. Applying `default` writes `theme = "default"`.
- `octo-tui` still touches no files. It calls `TuiOptions::save_theme`, which the
  `octo` binary implements with `config::save_theme`.
- Every save reads the file again. A file that doesn't parse, or a result that the
  config parser rejects, is left alone.
- The write goes to a temporary file that is renamed over the target. A symlinked
  config stays a link, the file keeps its permissions, and a missing file and its
  directory are created.
- A failed save keeps the theme for this client's run and shows the error in the
  status line.
- No protocol change.

## Consequences

- Other attached clients get the new theme at their next attach.
- Agent output stays unthemed, so the preview changes only octo's own UI.
- A config that was broken after attach blocks saving until it is fixed.
- A dangling config symlink is reported as an error, not replaced.
- Still no custom palettes.
