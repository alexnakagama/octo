Status: done 2026-12-11

# Manual splits
**Goal:** Show one agent full-size by default, with every agent of the workspace in the sidebar. The screen divides only when the user splits it.   **ADR:** `docs/decisions/0018-manual-splits.md` (written last; supersedes the grid in [0011](../../decisions/0011-tiled-layouts.md), keeps its per-pane sizing)

## Decisions
- A layout is a binary split tree whose leaves are `PaneId`s. No empty splits, and an agent is in at most one leaf (its PTY has one size).
- Invariant: `focused` is always a leaf of the current tree; no tree means no focus. Every focus change goes through one method, `App::show`.
- `show(id)`: already visible → focus it; hidden → it replaces the focused leaf. The replaced agent keeps running. This covers the sidebar, `n`/`p`, `a`, the overview and new agents.
- Splitting: prefix `|` (right) or `-` (down) opens a picker listing the workspace's hidden agents, then "new <profile>" rows. Esc leaves the layout untouched.
- Prefix `0` removes the focused split and keeps the agent running. `x` still closes the agent, and its split collapses.
- Prefix arrows move focus between splits; Shift+arrows resize by 5%. With a single leaf, plain arrows keep today's next/previous. `n`/`p`/`j`/`k` are unchanged.
- Mouse: drag the divider between side-by-side splits. Stacked splits have no divider (the lower header separates them) and resize by keyboard only, because clicking a focused header already toggles zoom.
- `z` still shows only the focused leaf. Splitting turns zoom off.
- If any leaf would be under 20×4, only the focused one is drawn. The tree is kept and comes back when there is room.
- The tree is client-only and remembered per workspace, next to focus and zoom. No protocol or daemon change.
- Config keys `layout` and `max_tiles` are still accepted but ignored: unknown keys stop octo from starting, so removing them would break existing files.

## Assumptions
- ⚠ Splits reset on detach. Keeping them would need daemon state and a protocol change.
- ⚠ The herdr match is the general model (sidebar plus opt-in splits), not its exact keys. Tabs are out of scope.
- `|`, `-` and `0` are free in `on_key_prefix` (checked).

## Touches
- `crates/octo-tui/src/split.rs` (new), `grid.rs` (deleted), `app.rs`, `view.rs`, `lib.rs` (modify)
- `crates/octo/src/{config.rs,main.rs}` (modify)
- `docs/architecture.md`, `docs/agents.md`, ADRs 0011 and 0018

## Risks
- `focused` is assigned directly in 5 places in `app.rs` (390, 401, 693, 713, 773) and in several tests. One missed write breaks the invariant, so make the field private to `app.rs` with a getter.
- `remove` must also prune trees saved in `views`, or a background workspace keeps a dead leaf.
- A spawn started from the picker finishes asynchronously: `PaneAdded` and `Spawned` arrive in either order, the target leaf may be gone by then, and a failed spawn must clear the pending split.
- Swapping agents in a split resizes them, so each sends a full snapshot. Same cost as changing focus past the tile cap today.
