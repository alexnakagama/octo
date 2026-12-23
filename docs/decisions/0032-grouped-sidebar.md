# ADR 0032: Sidebar grouped by state

Status: Accepted, amended by [ADR 0033](0033-slim-sidebar.md) (narrow form),
[ADR 0093](0093-quiet-agents-keep-stats.md) (height of a focused quiet agent) and
[ADR 0095](0095-attention-glyphs.md) (glyphs of agents that need the user)

Update: the flat list is the default again. The headings were more than was wanted;
the colored ball is enough. The grouped sidebar is opt-in.

Update: the sidebar no longer shows the time in the state, in either layout, and
neither does the pane header. The overview still does.

Update (2026-12-23): the grouped sidebar is the default again, reversing the first
update. `sidebar_order = "created"` keeps the flat list, the only one that can be
reordered by dragging ([ADR 0086](0086-sidebar-drag-sort.md)).

Update (2026-12-23): a thin rule in the border color fills the space between a
heading's name and its count.

Date: 2026-12-12

Amends the sidebar order of [ADR 0017](0017-agent-rename-and-sidebar-order.md) and
the equal row heights of [ADR 0021](0021-ui-polish.md).

## Context

The attention order put waiting agents first, but every entry looked alike: which
ones needed the user had to be read row by row, and idle agents took as much room
as blocked ones.

## Decision

- `SidebarOrder::Attention` is drawn under the headings NEEDS YOU, WORKING and QUIET,
  each with its count. Empty groups aren't drawn. It is now the default;
  `"created"` keeps the flat list. Prefix `S` and the config values are unchanged.
- NEEDS YOU is `PaneInfo::needs_attention()` (PR trouble included) in attention
  order. WORKING (working, starting) and QUIET (idle, exited) sort by id, so rows
  inside them don't move.
- A pane enters NEEDS YOU at once. Any other move waits until its state has held for
  3 s (`GROUP_HOLD_MS`): without hooks any output means 1.5 s of "working", so each
  shell command would move its row twice.
- The shown group is stored on `PaneEntry`, so drawing, clicks and next/previous
  agree.
- Height depends on the group and on having a worktree, never on content: NEEDS YOU
  2 lines (3 with a branch), WORKING 2, QUIET 1.
- The first layout that fits: a blank row between groups; no blank rows; one line
  per entry; no headings, scrolled to the focused agent.
- Entries have no number (`1-9` switches workspaces) and no state word (the heading
  says it). The age is on line 1; line 2 is the activity or title; line 3 has the
  base, PR and change stats. Without a line 3 those go on line 1 if they fit.
- QUIET names are muted unless focused. The title is ` octo ` with no count; the
  flat list keeps its count.
- `App::new` still starts in `Created` (`run` applies the configured order), so test
  constructors keep their order.

No new theme roles, config keys, dependencies or protocol fields.

## Deviations from the plan

- Lines 2 and 3 start under the name (column 3), not at the flat list's column 5.

## Consequences

- For up to 3 s a row's glyph can disagree with its heading.
- Agents that exited with an error stay in QUIET, with their red `✗`.
- Users who never set `sidebar_order` now get the grouped sidebar.
