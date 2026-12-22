Status: done 2026-12-22
# Drag to sort the sidebar
**Goal:** Drag an agent up or down in the flat sidebar to set its order; the daemon keeps it.   **ADR:** new 0086 (task 7); amends 0014, 0017, 0033

## Decisions
- `PaneInfo.order: u32`, starting as the pane's id — new agents land last without a counter.
- A move permutes the `order` values the workspace's panes already hold — values stay unique and below any new id.
- `ClientMsg::MovePane { pane, to }`: `pane` takes the place of `to`, those between shift by one — one rule for both directions.
- No manifest change: `saved()` lists panes by `order`, and a restore numbers them in list order.
- `App.panes` stays id-sorted; `current_panes()` yields `(order, id)` — sidebar, rail, `n`/`p`, status index and close-fallback follow it.
- A press still focuses at once. The drag shows a marker, not a live reorder — sub-agent trees make row heights uneven, so rows would jump under the pointer.
- Only in `SidebarOrder::Created` (user's choice); the attention order ignores drags.

## Assumptions
- The slim rail can be dragged too: it already yields `Target::Sidebar`.
- Releasing outside an agent row cancels. No keyboard equivalent, no auto-scroll, no drop on another workspace.
- The overview and phone view keep their own order.
- ⚠ "Created" stays the config value and enum name, though the order can now be changed by hand.

## Touches
- `octo-protocol`: `messages.rs`, `lib.rs` · `octo-core`: `engine.rs` · `octo-server`: `connection.rs`
- `octo-tui`: `app.rs`, `view.rs` · tests that build a full `PaneInfo` (task 1)
- docs: `README.md`, `docs/architecture.md`, ADR 0086

## Risks
- One move sends several `PaneUpdated`; a client may draw a half-applied order for a frame. `(order, id)` keeps it deterministic.
- `restart` takes the pane out of the map for a moment: `order` must travel in `Reuse`, or a restarted agent jumps back.
