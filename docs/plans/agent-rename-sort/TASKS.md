# Tasks: rename agents and sort the sidebar
Status: not started

- [ ] 1. Add `ClientMsg::RenamePane` and bump the protocol version
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` | read: `crates/octo-protocol/src/messages.rs:238-301`, `lib.rs:16`
  - contract: `RenamePane { pane: PaneId, name: String }` appended after the last `ClientMsg` variant; `PROTOCOL_VERSION = 11`
  - done: `cargo test -p octo-protocol`

- [ ] 2. Implement `Engine::rename_pane`
  - edit: `crates/octo-core/src/engine.rs` | read: `engine.rs:177-186` (rename_workspace), `engine.rs:720-740` (PaneUpdated emit)
  - contract: `pub fn rename_pane(&self, id: PaneId, name: String) -> Result<(), CoreError>`. Trims the name; an empty name or unknown pane gives an error; sets `info.name` under the pane lock and emits `PaneUpdated`; `saved()` returns the new name.
  - tests: `rename_pane_updates_info_and_saved`, `rename_pane_rejects_empty`
  - done: `cargo test -p octo-core rename_pane`

- [ ] 3. Handle `RenamePane` in the server and add `octo rename`
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo/src/main.rs` | read: `connection.rs:179-182`, `main.rs:86-95` (Send), `main.rs:620-623`, `main.rs:656` (find_pane)
  - contract: dispatch mirrors RenameWorkspace; `Cmd::Rename { pane: String, name: String }` resolves through `find_pane`
  - done: `cargo build -p octo && cargo test -p octo-server`

--- session cut: core/server -> tui ---

- [ ] 4. Rename the focused pane with prefix `r`
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:162-167` (PromptFor), `app.rs:879-906` (on_key_prompt), `app.rs:1242-1246` (`,`)
  - contract: `PromptFor::RenamePane(PaneId)`; `r` with a focused pane sets `input` to its name; Enter sends `ClientMsg::RenamePane`, but an empty or unchanged name sends nothing; with no focused pane `r` does nothing
  - tests: `prefix_r_renames_focused_pane`, `rename_pane_empty_sends_nothing` (copy `workspace_prefix_commands` :1555)
  - done: `cargo test -p octo-tui rename`

- [ ] 5. Show the rename prompt and the `r` hint
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:550-600`, `view.rs:682-686`
  - contract: the Prompt status reads `rename agent:` or `rename workspace:` depending on `PromptFor`; prefix hints gain `r rename` right after `c new`
  - done: `cargo test -p octo-tui view`

- [ ] 6. Add `SidebarOrder` and `App::sidebar_order`
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:307` (current_panes), `app.rs:680-750` (overview_order, waiting_by_age, focus_offset)
  - contract: `pub enum SidebarOrder { Created, Attention }`, `App.sidebar_order: SidebarOrder`, `pub fn sidebar_order(&self) -> Vec<PaneId>` (current workspace only); `focus_offset` walks this order; prefix `S` toggles the order
  - tests: `attention_order_puts_waiting_first`, `created_order_is_insertion`, `next_follows_sidebar_order`
  - done: `cargo test -p octo-tui order`

- [ ] 7. Draw the sidebar in `sidebar_order`
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:309-411`
  - contract: `sidebar_rows`, the numbering in `draw_sidebar` and `sidebar_entry` iterate `app.sidebar_order()`; `tile_areas` is unchanged; the sidebar title shows `octo · attention` when that order is on
  - tests: extend the existing sidebar hit test with Attention order
  - done: `cargo test -p octo-tui sidebar`

- [ ] 8. Add the `sidebar_order` config key and pass it into the TUI
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `crates/octo-tui/src/lib.rs` | read: `config.rs:13-49`, `config.rs:~141` (merge), `main.rs:430-436`, `lib.rs:113`
  - contract: `RawConfig.sidebar_order: Option<String>`; an unknown value is a config error naming the allowed values; `Config.sidebar_order: SidebarOrder` (default Created) → TUI options → `App::new(.., sidebar_order)`
  - tests: `parses_sidebar_order`, `rejects_bad_sidebar_order`
  - done: `cargo test -p octo config`

## Fresh session
- [ ] 9. Run Verify, then try it by hand: `cargo run -p octo -- --session t`, rename with `r`, `octo --session t kill-server`, restart, and check the name survives
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
- [ ] 10. Write `docs/decisions/0017-agent-rename-and-sidebar-order.md` from `git diff` + `PLAN.md`; document `r`, `S`, `octo rename` and `sidebar_order` where the keys and config are documented
  - done: records shipped behavior and deviations from `PLAN.md`
