# ADR 0097: Workspace cards

Status: Withdrawn 2026-12-24 (the cards were removed; `Ctrl-B g` opens the list again, as in
[ADR 0015](0015-workspaces.md))
Date: 2026-12-23

Amends [ADR 0015](0015-workspaces.md) (what `Ctrl-B g` opens). Reuses the card grid of
[ADR 0026](0026-overview-cards.md).

## Context

`Ctrl-B g` opened a list of workspaces and their panes. Picking a project meant reading
names: nothing showed what each one looks like or how its agents are doing at a glance.

## Decision

`Ctrl-B g` opens a card per workspace.

- **When:** there are 2 or more workspaces and the cards fit. Otherwise it opens the
  list, as before. `Tab` swaps cards and list, keeping the workspace.
- **A card** is titled `N name`, the current one marked. Its border is the accent color
  when selected, else the waiting color if an agent there waits, else muted. Cards are
  at most 60×16 and the grid is centered. The top border also counts the workspace's
  panes by state, as the sidebar's summary does; the name wins when both don't fit.
- **Mini-map:** the workspace's split tree at card size. A tile shows the pane's state
  glyph in its color, and its name if it fits; tiles under 3×3 have no border. With
  room for a second row (8 columns or more) it adds the agent's activity, or else the
  last line of its output above the input box; a permission or question the agent
  waits on is in the waiting color. A
  workspace never opened shows its first pane, as switching to it would. Zoom is
  ignored. Panes in no tile are glyphs on a `+` row.
- **Footer:** the folder (the workspace's, else its first pane's) and the summed `+a −d`
  of its agents' changes, left out when zero.
- **Keys:** arrows or `hjkl` move, Enter opens, `1`–`9` open by number, `q`, `g` or Esc
  close. The wheel moves by row, a click on a card opens it and a click outside closes.
- If the terminal shrinks or workspaces close so that cards can't show, they turn into
  the list on the same workspace.

TUI only: no protocol, daemon or config change.

## Consequences

- `g` then `j` and Enter now picks a workspace, not an agent. Press `Tab` first, or use
  the command palette, to reach one agent.
- Agents without a worktree report no changes, so they add nothing to the footer.
- Not offered from a card: new, rename and close, clicking a single tile, the git branch.
