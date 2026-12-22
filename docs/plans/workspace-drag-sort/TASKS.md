# Tasks: drag to sort workspaces
Status: not started

- [ ] 1. Add the order and the move to the protocol and engine
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs`, `crates/octo-core/src/engine.rs`
  - read: `messages.rs:326-334,740-755` | `engine.rs:274-346,365-410,474-487,629-657,700-730`; test pattern `engine.rs:2755-2839`
  - contract: `WorkspaceInfo.order: u32` (last field); `ClientMsg::MoveWorkspace { workspace: WorkspaceId, to: WorkspaceId }` (last variant); `PROTOCOL_VERSION` 34 -> 35
  - contract: `Engine::move_workspace(&self, id: WorkspaceId, to: WorkspaceId) -> Result<(), CoreError>` — all under the workspaces lock; `WorkspaceUpdated` per changed one; `NoSuchWorkspace` if either is unknown; same id is a no-op
  - contract: `order` = id in `new`, `create_workspace`, `restore_workspaces`; `workspaces()`, `saved()` and the `None` case of `resolve_workspace` use `(order, id)`
  - tests: `move_workspace_left_and_right`, `move_workspace_order_is_saved` (pane indexes still point at their workspace), `move_workspace_keeps_new_ones_last`, `move_workspace_sets_the_default`
  - done: `cargo test -p octo-core workspace`

--- session cut: core -> server ---

- [ ] 2. Handle the message in the daemon
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs`
  - read: `connection.rs:278-292` | `attach.rs:1284-1300,1746-1764`
  - contract: `MoveWorkspace` -> `engine.move_workspace`, reply `Ok` or `Error`
  - tests: `move_workspace_reaches_clients` (`WorkspaceUpdated` arrives; a new `Welcome` lists them in the new order)
  - done: `cargo test -p octo-server --test attach workspace`

--- session cut: server -> tui ---

- [ ] 3. Keep `App.workspaces` in the user's order
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs`; test literals only: `crates/octo-tui/src/status.rs:625`, `crates/octo/src/main.rs:1007`
  - read: `app.rs:862-864,1516-1529,4398-4404`; find literals with `grep -rn "WorkspaceInfo {" crates`
  - contract: sort by `(order, id)` in `App::new` and after every `WorkspaceAdded`/`WorkspaceUpdated`, not only on insert; test helpers use `order: id`
  - tests: `workspaces_follow_the_manual_order` (list, `1`-`9`, `(`/`)`; `current` unchanged by a move)
  - done: `cargo test -p octo-tui workspace && cargo test -p octo find_workspace`
- [ ] 4. Drag in the bar, and open the menu on release
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` (one test)
  - read: `app.rs:598-605,3170-3198,3284-3326,7139-7150,7236-7435,7545-7625` | `view.rs:6794-6818`
  - contract: `pub struct WorkspaceDrag { pub workspace: WorkspaceId, pub over: Option<WorkspaceId>, menu: bool }`; `App.workspace_drag: Option<WorkspaceDrag>`
  - contract: a left press on `Target::Workspace(id)` in Normal/Scroll/Diff starts it, `menu` = `id` was already current; a drag to any other target clears `menu` for good; `over` is set only over another entry
  - contract: release clears it, then: `over` set and both still exist -> `Action::Send(MoveWorkspace)`; else `menu`, released on its own entry and mode still Normal/Scroll/Diff -> `open_menu(MenuFor::Workspace(id))`; else nothing. A new press starts over (lost release)
  - tests: `workspace_drag_moves_it`, `workspace_drag_outside_cancels`, `workspace_drag_and_back_opens_no_menu`, `click_other_workspace_opens_no_menu`; existing menu tests now need press + release
  - done: `cargo test -p octo-tui workspace && cargo test -p octo-tui menu`
- [ ] 5. Draw the drop marker in the bar
  - edit: `crates/octo-tui/src/view.rs`
  - read: `view.rs:955-1000,1081-1099,6678-6691,6849-6909`
  - contract: `draw_bar` puts `◂` (target is left of the dragged one) or `▸` in the last column of the `over` entry, a trailing space today, so widths and hit-testing don't change
  - tests: `workspace_drag_marks_the_drop_entry` (both directions with 3 workspaces; gone after release)
  - done: `cargo test -p octo-tui workspace_drag`

## Fresh session
- [ ] 6. Write `docs/decisions/0087-workspace-drag-sort.md` from `git diff` + `PLAN.md`; update `README.md:79`, `docs/architecture.md:239`
  - done: ADR records shipped behavior and deviations; Verify from `CLAUDE.md` passes
