# ADR 0019: Themes

Status: Accepted
Date: 2026-12-11

Adds the `theme` key to the config file; its rules are those of
[ADR 0009](0009-config-file.md).
The sidebar rows were later changed by [ADR 0021](0021-ui-polish.md).
Amended by: [ADR 0040](0040-diff-design.md) (the `octo` preset and computed tints),
[ADR 0099](0099-custom-themes.md) (custom themes).

## Context

UI colors were literals spread over `view.rs`, so the look could not be changed, and
some areas set only a foreground or a background. The sidebar and menus were also
hard to scan.

## Options considered

### A. User-defined palettes in the config file
Most flexible, but every color role becomes part of the config format, which is
hard to take back. Not done.

### B. Detect a light or dark terminal and adapt
Detection is unreliable across terminals. Rejected.

### C. Built-in presets picked by name (chosen)

## Decision

**Option C.**

- `Theme` is a `Copy` struct of color roles in `octo-tui`, with no trait and no new
  dependency. The config crate only calls `Theme::parse`.
- Presets: `default`, `catppuccin-mocha`, `catppuccin-latte`, `tokyo-night`,
  `gruvbox-dark`. An unknown name is a config error that lists the valid ones.
- `default` keeps the previous ANSI and indexed colors, with `text` and `base` left
  to the terminal. The other presets are RGB.
- Every chrome area, including the empty screen, sets foreground and background, so
  a light preset works on a dark terminal and the reverse.
- Agent output (`widget.rs`) is never themed.
- The theme is read once, at attach. It is client-only: no protocol or daemon change.

Sidebar and menus:

- Only `waiting` and `exited` are spelled out; other states show just the glyph. The
  pane header still names every state.
- The focused entry has an accent `▌` on every line; agents visible in a split keep `▎`.
- Change stats use the `ok` and `error` colors, and the title row shows the agent
  count when it fits.
- A blank row separates entries only when all of them fit, so long lists lose no space.
- Menus have rounded borders and no extra padding.

## Consequences

- Terminals without truecolor approximate or garble the RGB presets.
- Under a non-default preset, agent panes keep the terminal's own colors, which may
  clash with the chrome.
- No live theme picker or custom palettes.
- While doing this, a bug was fixed: mouse hit-testing ignored the sidebar title row,
  so clicks on an entry landed one row off. Drawing and hit-testing now share the
  sidebar's frame (`sidebar_block`).
