# ADR 0043: Profile icons (which agent a pane runs, at a glance)

Status: Accepted
Date: 2026-12-13

## Context

A pane's name doesn't say which agent it runs: it can be renamed, and the command can be
overridden. Telling Claude from Codex or a shell meant reading each name.

## Decision

- **Wire type:** `PaneInfo` gains `profile: String`, the profile the pane was spawned
  from. A restored pane gets it from the manifest, which already stored it.
  `PROTOCOL_VERSION` 16 → 17.
- **Icons are client-only.** The engine and the protocol carry the profile name; the
  glyphs and colors live in `octo-tui/src/icons.rs`. Unicode characters, no images.
- **Built-in icons:**

  | Profile   | Glyph | Color            |
  |-----------|-------|------------------|
  | `claude`  | `✻`   | orange `#D97757` |
  | `codex`   | `❂`   | theme text       |
  | `shell`   | `$`   | theme muted      |
  | any other | `›`   | theme muted      |

  Only Claude's color is fixed; the others follow the theme, so light themes work.
- **Config:** `icons = "unicode"` (default) or `"off"`; any other value is an error, which
  leaves room for `"image"` later. `[[icon]]` tables (`profile`, `glyph`, optional
  `color = "#rrggbb"`) change one profile's icon. They are separate from `[[profile]]`,
  which requires a `command`, so restyling a built-in doesn't mean redefining it. An
  override replaces the whole icon: without `color` it takes the theme color, also for
  `claude`. An empty glyph, a bad color, an unknown key or a repeated profile is an error.
- **Shown in:** the sidebar (both orders), overview cards and list, and pane headers,
  after the state glyph and before the name. It stays while renaming. The status line
  doesn't name the agent, so it has no icon.

## Consequences

- Names get 2 columns less (for a one-column glyph), which shows most in the slim sidebar
  ([0033](0033-slim-sidebar.md)). In the overview list the icon comes out of the name's
  column, so the columns after it don't move.
- `✻` and `❂` are East-Asian-Width neutral and take one column. A terminal or font that
  draws them wider would misalign the row; `[[icon]]` can replace them.
- A glyph's length isn't limited, so a long one leaves less room for the name.
- A client and a daemon on different protocol versions don't talk to each other: the
  daemon must be restarted after upgrading.

## Deviations from the plan

None in behaviour. `octo-tui` also re-exports `Color`, since the `octo` crate reads the
config and does not depend on `ratatui`.
