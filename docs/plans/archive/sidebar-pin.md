Status: done 2026-12-23
# Pin agents and shells in the sidebar
**Goal:** Keep chosen panes at the top of their workspace's sidebar whatever their state; the daemon remembers them.
**Builds on:** ADR [0032](../../decisions/0032-grouped-sidebar.md) (groups), [0086](../../decisions/0086-sidebar-drag-sort.md) (manual order). New: ADR 0094.
## Decisions
- `PaneInfo.pinned: bool`, set by `ClientMsg::PinPane { pane, pinned }` — a set, not a toggle, so two clients can't undo each other. `PROTOCOL_VERSION` 36 → 37.
- `SavedPane.pinned` with `#[serde(default)]` — old manifests still load; restore and restart both go through `SavedPane`, so both keep the pin.
- `App::current_panes()` sorts by `(!pinned, order, id)` — flat list, rail, `n`/`p`, status index and close-focus then agree without changes of their own.
- Grouped sidebar: `SidebarGroup::Pinned` heading above NEEDS YOU, in the accent color. A waiting pinned pane stays there; its glyph shows the state.
- `PaneEntry.group` stays state-only; new `PaneEntry::shown_group()` returns `Pinned` or `group`. `SidebarGroup::of` and the 3 s hold are untouched.
- Pinned rows get the height and muted name of their state group. Within PINNED the manual order applies, not waiting age.
- Flat list marker: `⚑` in accent replaces the space after the number, so widths don't change. The grouped list needs none: the heading says it.
- Rail too short for every pane: the summary keeps counting by state, so waiting pinned panes still show.
- Prefix `*` toggles the focused pane; the pane menu becomes Rename / Pin (or Unpin) / Close, with `p` as its key; the palette gets the command through `GROUPS`.
- Drag (flat list only) works between two pinned or two unpinned panes; across that line it is ignored, since the move would not show.
## Assumptions
- `*` is fine as the key (`p` and `P` are taken).
- Overview, board, phone view and navigator keep their own order; no `octo pin` CLI command, no config key.
- ⚠ "Oldest waiting" (prefix `a`) ignores pins.
## Touches
- `octo-protocol`: `lib.rs`, `messages.rs` · `octo-core`: `engine.rs`, `manifest.rs`, `pane.rs` · `octo-server`: `connection.rs`, `tests/attach.rs`
- `octo-tui`: `app.rs`, `view.rs`, `commands.rs`
- Test fixtures that build `PaneInfo` (listed in task 2) · docs
## Risks
- The bump refuses older clients: a running daemon must be restarted after upgrading.
- `MENU` is shared with the workspace menu; its tests pick Close by index, so pane tests shift to index 2 while workspace ones stay at 1.
- `⚑` may be missing or drawn wide in some fonts; check by eye in task 6.
