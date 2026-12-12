Status: done 2026-12-11

# Rename agents and sort the sidebar
**Goal:** Give agent panes your own names (stored in the daemon, seen by all clients, kept across restore), and optionally sort the sidebar so agents needing attention come first.   **ADR:** none yet (task 10 writes 0017)

## Decisions
- New `ClientMsg::RenamePane { pane, name }`, modelled on `RenameWorkspace`; bump `PROTOCOL_VERSION` 10 → 11.
- `Engine::rename_pane` changes `PaneInfo.name` and emits `PaneUpdated`. Persistence comes for free: `save_on_change` already re-saves on `PaneUpdated`, and `SavedPane.name` is restored. No manifest change.
- Names are trimmed. An empty name is refused (`CoreError`), so a pane always has a name.
- TUI: prefix `r` renames the focused pane, reusing `Mode::Prompt` with a new `PromptFor::RenamePane(PaneId)`, pre-filled with the current name. Clicking the pane header does nothing new (kept small).
- CLI: `octo rename <pane> <name>`, with the pane given as an id or a unique name (`find_pane`), like `send`/`wait`.
- Sort is a TUI-only view setting: `SidebarOrder::{Created, Attention}`. Config key `sidebar_order = "created" | "attention"`, default `created`, so nothing changes unless you opt in. Prefix `S` switches it at runtime.
- Attention order: waiting panes in `waiting_by_age` order, then Working, Starting, Idle, Exited, with ties broken by id.
- One function, `App::sidebar_order()`, drives the sidebar rows, their numbers, mouse hits and `n`/`p` focus, so what you see matches the keys.

## Assumptions
- ⚠ Tiled layouts keep creation order. Tiles moving around whenever a state changes would be disorienting; only the sidebar and `n`/`p` follow the sort.
- ⚠ Duplicate names are allowed. `find_pane` already reports an ambiguous name, and the id still works.
- The rename survives agent restarts and restore because `name` replaces the profile name. The profile itself is not shown anywhere else, so nothing is lost.
- "2" in the request meant this item (rename and sort), not the spawn dialog.

## Touches
- `crates/octo-protocol/src/{lib.rs,messages.rs}` (modify)
- `crates/octo-core/src/engine.rs`, `crates/octo-server/src/connection.rs` (modify)
- `crates/octo/src/{main.rs,config.rs}` (modify)
- `crates/octo-tui/src/{app.rs,view.rs,lib.rs}` (modify)
- `docs/agents.md` or README key table if it lists prefix keys; `docs/decisions/0017-*.md` (new)

## Risks
- Attention order moves rows while you're about to click. The mouse hit uses the same order at click time, so the result is correct, but a row may move just before the click. Opt-in default limits this.
- The prefix status line gets two more hints and is already too long. See the which-key idea; only `r rename` goes into the hints.
