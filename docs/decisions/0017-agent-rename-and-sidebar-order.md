# ADR 0017: Rename agents and sort the sidebar

Status: Accepted, amended by [ADR 0032](0032-grouped-sidebar.md) (order)
Date: 2026-12-11

## Context

Panes only had the name they were started with, and the sidebar always listed them in
creation order, so a waiting agent could sit at the bottom. Builds on
[0013](0013-attention-queue.md) (attention queue) and [0015](0015-workspaces.md)
(workspaces, which already had rename).

## Decision

- **Wire:** `ClientMsg::RenamePane { pane, name }`, appended last. `PROTOCOL_VERSION`
  10 → 11.
- **Engine:** `Engine::rename_pane` trims the name; an empty name or unknown pane is an
  error. It sets `info.name` under the pane lock and emits `PaneUpdated`. `saved()`
  returns the new name, so it survives a daemon restart.
- **CLI:** `octo rename <pane> <name>`, resolved through `find_pane`.
- **TUI:** prefix `r` opens a prompt (`rename agent:`) prefilled with the focused
  pane's name. An empty or unchanged name sends nothing. The workspace prompt reads
  `rename workspace:`.
- **Order:** `SidebarOrder { Created, Attention }`. `App::sidebar_order()` gives the
  current workspace's panes in that order; the sidebar rows, numbering, click hit
  test and next/previous focus all follow it. Tile layout is unchanged. Prefix `S`
  toggles; the sidebar title shows `octo · attention` when on.
- **Config:** `sidebar_order = "created" | "attention"`; anything else is a config
  error naming the allowed values.

## Deviations from the plan

- The configured order is set on `app.sidebar_order` in `run` from `TuiOptions`, not
  passed to `App::new`, to avoid touching every test constructor.

## Consequences

- Older clients and daemons are refused by the version bump.
- The order is a per-client view setting and is not saved with the session.
