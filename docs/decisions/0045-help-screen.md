# ADR 0045: Help screen (every key, in one overlay)

Status: Accepted
Date: 2026-12-13

## Context

The prefix menu and the [command palette](0031-command-palette.md) list the prefix
commands, but not the keys of the scroll, diff, overview and PR preview modes, nor what
the mouse does. Those were only in the status line of each mode, or in the code.

## Decision

- **Opening it:** `Command::Help`, key `?`, in the "View & session" group of
  `commands::GROUPS`, so the prefix menu and the palette ("Show all keys") pick it up.
- **Content** (`octo-tui/src/help.rs`): the prefix sections are built from `GROUPS`, so
  they can't drift. "Normal", "Scroll", "Diff", "Overview", "PR preview" and "Mouse"
  are hand-written tables. The prefix is written as configured (`Ctrl-B`).
- **State:** `Mode::Help { scroll }`. `Esc`, `q` and `?` close it; `j`/`k`, the arrows,
  `PageUp`/`PageDown`, `g`/`G` and `Home`/`End` scroll. The wheel scrolls and a click
  outside closes it. Nothing reaches the agent while it is open.
- **Layout:** a centered overlay above the status line, at most 96 columns wide and as
  tall as its content, over a faded background. Two columns when the inner width is at
  least 72, otherwise one. Keys are drawn as chips (`surface_focused` background, bold
  `text`), labels in `muted`. `keycap` in `view.rs` is a local helper for now.
- **Footer:** `octo <version> · theme <name>` (`custom` if no preset matches), plus
  `· server <version>` when the daemon's `Welcome.server_version` differs.
- **Status line:** badge `HELP`, hint `j/k scroll  esc close`.
- Client only: no protocol, config or daemon change.

## Consequences

- The hand-written tables can drift from the handlers, and no test catches it. When
  changing keys, check the matching section of `help.rs`:
  - "Normal": the keys handled outside the prefix, `:` and the doubled prefix.
  - "Scroll": `on_key_scroll`.
  - "Diff": `on_key_diff`.
  - "Overview": `on_key_overview`.
  - "PR preview": `on_key_pr_preview`.
  - "Mouse": `on_mouse`.
- At most terminal sizes the content doesn't fit, so it scrolls.

## Deviations from the plan

- The plan kept the scroll entirely in the mode. `App::help_bounds` (maximum scroll and
  rows per page) was added, set by the event loop like `preview_size`, so that `k` and
  `PageUp` respond at once after scrolling past the bottom. Drawing clamps too.
- The plan's "Review" table is titled "PR preview", as `GROUPS` already has a "Review"
  group.
- The prefix shows as `Ctrl-B`, `Prefix`'s `Display`, not `^B`.
