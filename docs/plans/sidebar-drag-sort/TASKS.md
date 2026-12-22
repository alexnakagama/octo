# Tasks: Drag to sort the sidebar
Status: not started

- [ ] 1. Add the wire types and fill the new field everywhere
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs`, `crates/octo-core/src/engine.rs` (`Reuse`, `restart`, `start_pane`); mechanical `order: 0` in the test constructors the compiler lists (`grep -rn 'PaneInfo {$' crates`)
  - read: `crates/octo-protocol/src/messages.rs:441-489`, `crates/octo-core/src/engine.rs:50-58`, `:610-645`, `:808-900`
  - contract: `PaneInfo.order: u32` (last field; `id.0` for a new pane, `Reuse.order` on restart); `ClientMsg::MovePane { pane: PaneId, to: PaneId }` (last variant); `PROTOCOL_VERSION` 33 → 34
  - done: `cargo test -p octo-protocol && cargo check --workspace --all-targets`
- [ ] 2. Add `Engine::move_pane` and save in order
  - edit: `crates/octo-core/src/engine.rs` | read: `:343-359`, `:579-606`, tests `:2668-2695`
  - contract: `pub fn move_pane(&self, pane: PaneId, to: PaneId) -> Result<(), CoreError>` — unknown pane or different workspaces is an error; `pane == to` is a no-op
  - contract: hold the `panes` lock throughout (then each `state`, as `restart` does); send `PaneUpdated` only for changed panes; `saved()` sorts by `(order, id)`
  - tests: `move_pane_down_and_up`, `move_pane_rejects_other_workspace`, `move_pane_order_is_saved`, `move_pane_order_survives_restart`, `move_pane_keeps_new_panes_last`
  - done: `cargo test -p octo-core move_pane`
- [ ] 3. Handle `MovePane` in the daemon
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` | read: `crates/octo-server/src/connection.rs:283-290`
  - contract: same shape as the `RenamePane` arm; test `move_pane_reaches_clients` sees `PaneUpdated` with the new `order`
  - done: `cargo test -p octo-server --test attach move_pane`

--- session cut: daemon -> tui ---

- [ ] 4. Follow `order` in the TUI
  - edit: `crates/octo-tui/src/app.rs` | read: `:950-998`, `:1955-1990`, tests `:5540-5680`
  - contract: `current_panes()` keeps its signature but yields `(order, id)`; the attention sort is unchanged; test `sidebar_follows_the_manual_order` also covers `n`/`p`
  - done: `cargo test -p octo-tui sidebar && cargo test -p octo-tui next_follows`
- [ ] 5. Add the drag state and send the move
  - edit: `crates/octo-tui/src/app.rs` | read: `:828-832`, `:3081-3160`, `:3240-3265`, tests `:7061-7076`, `:7525`
  - contract: `pub struct SidebarDrag { pub pane: PaneId, pub over: Option<PaneId> }`; `App.sidebar_drag: Option<SidebarDrag>`
  - contract: left press on `Target::Sidebar` in Normal/Scroll/Diff with `Created` order sets it, besides focusing; handle it next to the divider `drag` branch, before wheel/passthrough
  - contract: `Drag(Left)` sets `over` (`None` off the rows or on itself); `Up` clears it and returns `Action::Send(ClientMsg::MovePane { pane, to })` if `over` is set
  - contract: cancel if either pane is gone or not in the current workspace, or the order is no longer `Created`
  - tests: `sidebar_drag_moves_an_agent`, `sidebar_drag_plain_click_only_focuses`, `sidebar_drag_outside_cancels`, `sidebar_drag_is_off_in_attention_order`
  - done: `cargo test -p octo-tui sidebar_drag && cargo test -p octo-tui mouse`
- [ ] 6. Draw the drop marker
  - edit: `crates/octo-tui/src/view.rs` | read: `:1013-1075`, `:1090-1160`, tests `:4033-4050`, `:4851-4890`
  - contract: with `over` set, the last column of that entry's first line shows `▲` (dragging up) or `▼` (down) in `theme.accent`, in both sidebar and rail; nothing is drawn otherwise
  - test: `sidebar_drag_marks_the_drop_row`, including `hit` → `on_mouse` from press to release
  - done: `cargo test -p octo-tui sidebar_drag`

## Fresh session
- [ ] 7. Write `docs/decisions/0086-sidebar-drag-sort.md` from `git diff` + `PLAN.md`; mention dragging in `README.md` (sidebar text) and `docs/architecture.md:236-241`; run Verify
  - done: ADR records shipped behavior and deviations; `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
