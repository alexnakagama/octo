# ADR 0075: Exit summary card

Status: Accepted
Date: 2026-12-17

Builds on [ADR 0003](0003-agent-state.md) and [ADR 0023](0023-welcome-and-dialogs.md).

## Context

When an agent exited, its tile kept showing the last screen as if nothing had
happened. Only the header said `exited` and the code.

## Decision

An exited pane dims its last screen and draws a centered card on top
(`overlay_block` over `Clear`, in `draw_pane`):

```
✔ finished                  ok     (exit code 0)
✘ exit code N               error
✘ killed by signal          error  (no code)
ran 42m · exited 3m ago
ctrl+b x close
```

- Protocol: new `PaneInfo.spawned_at: u64` (Unix epoch ms, `0` = unknown), set by
  `octo-core` at spawn from the same `now_ms()` as `state_since`. State changes never
  touch it. `PROTOCOL_VERSION` 26 → 27, since postcard has no optional trailing fields.
- `ran` is `state_since - spawned_at` (exit time minus spawn), formatted with
  `age_label`; left out when `spawned_at == 0`. `exited … ago` needs `state_since != 0`.
- Dimming is `TermView::dim(bool)`, which adds `Modifier::DIM` to every drawn cell.
  Selection and search-match styles are unaffected. DIM is a modifier, not a theme
  color, so the rule that only chrome is themed still holds.
- The card and the dimming are shown only when the pane is exited, has no selection,
  isn't being searched (the focused pane with an open search), isn't scrolled back,
  and the tile is at least 24×5. Otherwise the output stays fully readable and the
  header still carries the exit code.
- The one hint line is `{prefix} x close`, the only action on an exited pane.
- Only `draw_pane` gets the card. Overview cards and the phone view are unchanged.

## Consequences

- A restored pane gets `spawned_at` at its respawn, so `ran` counts from the restore.
- `DIM` is faint or a no-op on some terminals; the card still reads.
- Old clients and servers refuse each other on the version bump, as for any
  protocol change.
- No deviation from the plan. `docs/agents.md` doesn't describe how exited panes
  look, so it is unchanged.
