# ADR 0073: Toast notifications

Status: Accepted
Date: 2026-12-17

## Context

Transient messages were a single "flash" in the status line. A new message overwrote
the last one, it hid the status line's context while it showed, it was easy to miss,
and a message about an agent gave no way to get to that agent.

## Decision

**Client only.** No protocol, daemon or `octo-core` change. `toast.rs` holds the model,
`view` draws it.

**Toasts replace the flash.** `set_flash` is still the entry point for messages and
pushes an `Info` toast. The status line no longer shows messages, so its context stays
on show.

**Agent events.** For a pane that isn't focused: starting to wait is a `Waiting` toast
(under the existing 10-second cooldown), pull request trouble is a `Warn` toast, and
exiting is `Done` (`<name> finished`, also when there is no exit code) or `Failed`
(`<name> failed (exit <code>)`). Waiting and PR trouble send the bell and desktop
notification as before. Exits are shown in octo only.

**Stack.** Newest first, at most three, each for 4 seconds. A new toast about a pane
replaces that pane's previous one. There is no config key to turn them off.

**Placement.** Top right of the main area, below the workspace bar, drawn above
everything including overlays. Three rows each, one line of text, at most half the main
area's width and cut with `…` by display width. Toasts that don't fit in the height are
not drawn. The border and glyph take the kind's theme color, and with animations on the
border fades out over the last 500 ms where the theme can be blended.

**Click.** In normal mode a toast is hit before anything under it, so the click never
reaches the agent. A left click dismisses the toast and, if it is about a pane that
still exists, shows that pane.

## Deviations from the plan

- None in behavior. `App::flash()` was to stay for existing tests; with the status line
  no longer reading it, it is compiled only for tests. It sees only `Info` toasts, so
  the test for a waiting notification asserts on the toast itself.

## Consequences

- A toast can cover the top right of the focused pane for up to 4 seconds, and can draw
  over an open overlay. Outside normal mode it can't be clicked away.
- Messages that used to be in the warning color, errors from the daemon included, are
  `Info` toasts in the accent color.
- A long message gets at most half the main area on one line, so more of it can be cut
  than in the status line.
- A burst of more than three messages or events drops the oldest before its 4 seconds
  are up.
