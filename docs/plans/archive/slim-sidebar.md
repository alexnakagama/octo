Status: done 2026-12-12
# Slim sidebar
**Goal:** The sidebar never disappears: prefix `s` and narrow terminals shrink it to a 5-column rail with the count and state of every agent in the workspace.
**ADR:** new 0033; amends [0032](../../decisions/0032-grouped-sidebar.md)
## Decisions
- Prefix `s` switches full ↔ slim; there is no hidden state. The sidebar starts full, as today.
- Width picks the rest: full needs 70 columns, as today; under that the rail is used; under 45 (rail + 40) nothing is drawn.
- The rail is a separate `Areas::rail`, exclusive with `Areas::sidebar`. So `renames_in_place` sees no sidebar and falls back to the rename dialog without changes.
- Grouped order: per group, its count (bold, group color), then one row per agent with `sidebar_marks` + `state_glyph`. A blank row between groups goes first when height is short.
- Flat order (`Created`): the total (muted), then the agents in creation order, so the rail matches `n`/`p`.
- If the agents don't fit, only one summary row per non-empty group is drawn, in either order: glyph + count. The glyph carries the meaning without color.
- Rail agents hit-test as the existing `Target::Sidebar(id)`, so click to focus and the right-click menu work as they are. Counts aren't clickable.
- It reuses `sidebar_block()` (blank title row), so the first row lines up with the full sidebar.
- No new theme roles, config keys, dependencies or protocol fields.
## Assumptions
- ⚠ Losing the fully hidden state is fine; zoom (one pane) still shows the rail.
- Like the full sidebar, the rail covers the current workspace only. The status line keeps the total across workspaces.
- Counts over 99 are drawn as `99`; there is no hover or name in the rail.
- Out of scope: the status line redesign, an agent strip, a config key for the starting width.
## Touches
- `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/lib.rs` (modify)
- `docs/agents.md`, `docs/architecture.md`, `docs/decisions/0032-grouped-sidebar.md` (modify), `docs/decisions/0033-slim-sidebar.md` (new)
## Risks
- Terminals of 45–69 columns lose 5 columns of agent output.
- Toggling still resizes every visible pane's PTY, as it does today.
- Drawing and `hit` must both use `rail_rows`, or clicks land on the wrong agent.
