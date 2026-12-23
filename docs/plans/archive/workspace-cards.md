Status: done 2026-12-23
# Workspace switcher with previews
**Goal:** `Ctrl-B g` opens a card per workspace with a mini-map of its splits coloured by agent state, so you can pick a project by sight.
**Builds on:** ADR [0015](../../decisions/0015-workspaces.md) (workspaces, navigator), [0026](../../decisions/0026-overview-cards.md) (card grid). New: ADR 0097.
## Decisions
- TUI only: no protocol, daemon or config change. Everything comes from `PaneInfo`, `WorkspaceInfo` and `App::views`.
- New `Mode::WorkspaceCards { selected: WorkspaceId }` beside `Mode::Navigator` — the list keeps its row selection and code. An id, not an index, so a card stays selected when workspaces move.
- `g` opens cards when they fit and there are 2+ workspaces, else today's list. `Tab` swaps both ways, keeping the workspace; it does nothing in the list when cards can't show.
- `App::workspace_cols` (0 = no cards) is set by the event loop like `overview_cols`. It defaults to 0, so existing navigator tests still open the list.
- If a resize or a closed workspace makes cards impossible while open, the mode becomes the list on the same workspace.
- Mini-map: the real split tree at card size. The current workspace uses `App::splits`, others `App::views`, and one never opened shows its first pane, as `load_view` would. Zoom is ignored.
- Tiles show `sidebar_glyph` in its colour, plus the agent's name if it fits. Panes not in a tile are glyphs on a `+` row under the map.
- Card title `N name`, with the current one marked. Border: accent when selected, else waiting colour if `waiting_in > 0`, else muted.
- Footer: folder on the left, summed `+a −d` of its panes' `changes` on the right. Folder is the workspace's `cwd`, else its first pane's, through `tilde`.
- Cards reuse `cards::Grid`, capped at 60×16 each and centred, so two workspaces don't fill a big screen.
- Keys: `hjkl`/arrows move, Enter opens, `1`-`9` open by number, `q`/`g`/Esc close. Wheel moves by row, a click on a card opens it.
## Out of scope
- New, rename and close from a card; clicking a single tile; git branch in the footer.
## Assumptions
- Agents without a worktree have no `changes`, so they add nothing to the sum; the footer omits a zero sum.
- ⚠ With one workspace `g` keeps opening the list, as a single card says less than the list.
- ⚠ `g` then `j`/Enter now picks workspaces, not agents. `Tab` first, or the palette, reaches one agent.
## Touches
- `crates/octo-tui/src/`: `app.rs`, `view.rs`, `cards.rs`, `status.rs`, `lib.rs` (modify)
- `docs/agents.md`, `README.md` (modify), `docs/decisions/0097-workspace-cards.md` (new)
## Risks
- Tiles get tiny with many splits: under 3×3 a tile must draw only its glyph, and an empty rect nothing (`Node::areas` can return zero sizes).
- Drawing and hit-testing must share one rect function, as `overview_grid` does, or clicks land on the wrong card.
