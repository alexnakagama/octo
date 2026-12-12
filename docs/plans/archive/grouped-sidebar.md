Status: done 2026-12-12
# Sidebar grouped by state
**Goal:** The sidebar shows agents under NEEDS YOU / WORKING / QUIET, with more detail the more they need you.
**ADR:** new 0032; amends [0017](../../decisions/0017-agent-rename-and-sidebar-order.md) (order) and [0021](../../decisions/0021-ui-polish.md) (equal row heights)
## Decisions
- Groups replace how `SidebarOrder::Attention` is drawn. `Created` keeps today's flat list, numbers and title count. Prefix `S` and the config values are unchanged.
- `Attention` becomes the default, in both the enum and the config. `App::new` sets `Created` explicitly (`run` overrides it), so existing tests keep their order.
- NEEDS YOU = `PaneInfo::needs_attention()` (so PR trouble counts). WORKING = working, starting. QUIET = idle, exited. Empty groups aren't drawn.
- A pane enters NEEDS YOU at once; any other move waits until its state is 3 s old. Without hooks, any output means 1.5 s of "working" (`octo-core/src/agent.rs:23`), so each shell command would move its row twice.
- The shown group is stored on `PaneEntry`, so drawing, clicks and `n`/`p` agree.
- NEEDS YOU keeps the attention order; the other groups sort by id only, so rows inside them don't move.
- Height depends on the group and on having a worktree, never on content: NEEDS YOU 2 lines (3 with a branch), WORKING 2, QUIET 1.
- Grouped entries drop the number (`1-9` switches workspaces) and the state word (the heading says it); the age moves to line 1. The glyph always shows the live state.
- No new theme roles, config keys, dependencies or protocol fields.
## Assumptions
- ⚠ Grouped by default is wanted, even though rows move. To keep it opt-in, skip task 4.
- ⚠ 3 s is long enough for shells and short enough for agents; tune by hand in task 5.
- Agents that exited with an error stay in QUIET, with their red `✗`.
- Out of scope: the `octo` theme, the glow when an agent starts waiting, the directory in pane headers, border styles, the status line.
## Touches
- `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs`, `crates/octo/src/config.rs` (modify)
- `docs/agents.md`, `docs/architecture.md`, `docs/decisions/0017-*.md`, `docs/decisions/0021-*.md` (modify), `docs/decisions/0032-grouped-sidebar.md` (new)
## Risks
- For up to 3 s a row's glyph can disagree with its heading. That is the price of rows that don't jump.
- `hit`, `renames_in_place` and `draw_sidebar` must all keep using `sidebar_rows`, or clicks land on the wrong agent.
- Tests that set `panes[i].info.state` directly bypass the stored group; they need `app.tick()` first.
