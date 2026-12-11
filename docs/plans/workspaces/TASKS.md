# Tasks: Workspaces
Status: not started

- [ ] 1. Add workspace wire types and bump the protocol version
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs:16` | read: `messages.rs:1-20,100-140,185-300`
  - contract: `pub struct WorkspaceId(pub u32)` (same derives as `PaneId`); `pub struct WorkspaceInfo { id, name: String, cwd: Option<String> }`; `PaneInfo.workspace: WorkspaceId`; `SpawnRequest.workspace: Option<WorkspaceId>` (`None` from `SpawnRequest::profile`); `ClientMsg::{CreateWorkspace{name: Option<String>, cwd: Option<String>}, RenameWorkspace{workspace, name}, CloseWorkspace{workspace}}`; `ServerMsg::{WorkspaceCreated{workspace}, WorkspaceAdded(WorkspaceInfo), WorkspaceUpdated(WorkspaceInfo), WorkspaceRemoved{workspace}}`; `Welcome.workspaces: Vec<WorkspaceInfo>`; `PROTOCOL_VERSION = 9`
  - done: `cargo test -p octo-protocol`

--- session cut: protocol -> core ---

- [ ] 2. Keep workspaces in the engine
  - edit: `crates/octo-core/src/engine.rs` | read: `engine.rs:60-190,291-392,436-450`
  - contract: `Inner.workspaces: Mutex<BTreeMap<WorkspaceId, WorkspaceInfo>>`, seeded with `1 "main"`; `workspaces() -> Vec<WorkspaceInfo>`; `create_workspace(name: Option<String>, cwd: Option<String>) -> WorkspaceId` (default name = id); `rename_workspace(id, name) -> Result<(), CoreError>`; `close_workspace(id) -> Result<(), CoreError>` (error if unknown or last; `close` each pane); `spawn` rejects an unknown workspace and resolves cwd as `req.cwd`, then workspace cwd; `EngineEvent::{WorkspaceAdded, WorkspaceUpdated, WorkspaceRemoved(WorkspaceId)}`; lock order: workspaces before panes
  - done: `cargo test -p octo-core engine::tests` (new: spawn_into_workspace_uses_its_cwd, close_workspace_kills_its_panes, cannot_close_last_workspace)
- [ ] 3. Manifest v2 with workspaces; load v1 (after: 1)
  - edit: `crates/octo-core/src/manifest.rs` | read: `manifest.rs:1-110`
  - contract: `VERSION = 2`; `Manifest.workspaces: Vec<SavedWorkspace { name, cwd: Option<String> }>`; `SavedPane.workspace: usize` (`#[serde(default)]`); `load` accepts 1 and 2 and turns v1 into one `main` workspace
  - done: `cargo test -p octo-core manifest::tests` (new: loads_v1_into_one_workspace, roundtrips_workspaces)
- [ ] 4. Save and restore workspaces in the engine (after: 2, 3)
  - edit: `crates/octo-core/src/engine.rs` | read: `engine.rs:191-290`
  - contract: `saved(&self) -> (Vec<SavedWorkspace>, Vec<SavedPane>)`; `restore_workspaces(&self, &[SavedWorkspace]) -> Vec<WorkspaceId>` (replaces the seeded `main` when there is any; empty → keep it); `restore(&self, saved: &SavedPane, workspace: WorkspaceId)`; `restore_orphans` puts orphans in the lowest-id workspace
  - done: `cargo test -p octo-core engine::tests::restore`

--- session cut: core -> server/client ---

- [ ] 5. Serve workspace messages and persist them
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/src/lib.rs`, `crates/octo-server/tests/attach.rs` | read: `connection.rs:100-180,289-318`, `lib.rs:160-270`
  - contract: `handle` arms: Create → `WorkspaceCreated`, Rename/Close → `Ok` or `Error`; `forward` maps the 3 new events; `welcome` fills `workspaces`; `restore_panes` restores workspaces first and maps `SavedPane.workspace` index → id (out of range → lowest id); `save_on_change` also saves on workspace events
  - done: `cargo test -p octo-server --test attach` (new: workspaces_survive_a_restart, close_workspace_removes_its_panes)
- [ ] 6. Client `Welcome.workspaces`; fix the CLI build
  - edit: `crates/octo-client/src/lib.rs:35-60`, `crates/octo/src/main.rs` | read: `main.rs:46-140,476-534`
  - contract: `Welcome { server_version, panes, profiles, workspaces }`; `ls` prints a workspace column (JSON gets the field for free)
  - done: `cargo build && cargo test -p octo-client`

--- session cut: server -> tui ---

- [ ] 7. App state: current workspace, per-workspace focus/zoom, filtering
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:179-320,350-530,587-598,1020-1040`
  - contract: `App.workspaces: Vec<WorkspaceInfo>`, `App.current: WorkspaceId`, `views: HashMap<WorkspaceId, (Option<PaneId>, bool)>`; `switch_workspace(id)` saves and loads focus and zoom; `visible`, `n`/`p` and the sidebar order use only `current`; `focus_next_waiting` and overview selection switch workspace; `on_server` handles the `Workspace*` messages (a removed `current` → lowest id); a new pane focuses only if it is in `current` or `pending_focus`; the spawn sets `workspace: Some(current)` and `cwd` per PLAN
  - done: `cargo test -p octo-tui app::tests` (new: switch_keeps_focus_per_workspace, waiting_jumps_across_workspaces, visible_only_current)
- [ ] 8. Prefix keys, name prompt, close confirm (after: 7)
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:120-162,850-1015`
  - contract: `C` → send `CreateWorkspace`, then `Mode::Prompt(PromptFor::Rename(id))` on `WorkspaceCreated`; `,` → rename prompt; `1`–`9`, `(`, `)` → switch; `&` → `Confirm(Pending::CloseWorkspace(id))`; `Pending::pane()` → `Option<PaneId>`; the prompt edits `App::input` (Enter sends `RenameWorkspace`, Esc cancels, empty keeps the name)
  - done: `cargo test -p octo-tui app::tests::prefix_commands`
- [ ] 9. Workspace bar, mouse target, prompt line (after: 7)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:20-205,388-524`
  - contract: `layout(area, show_sidebar, show_bar: bool)` → `Areas.bar: Option<Rect>` (top row when ≥2 workspaces); `draw_bar` shows `N:name` with the current one highlighted, plus `●k` waiting; `Target::Workspace(WorkspaceId)` in `hit`, handled in `App::on_mouse`; the status line shows the prompt in `Mode::Prompt` and the new keys in the prefix hints
  - done: `cargo test -p octo-tui view::tests` (new: bar_hidden_with_one_workspace, bar_shows_waiting_count, click_bar_switches)

--- session cut: tui -> cli ---

- [ ] 10. CLI `workspace` subcommands and `new --workspace`
  - edit: `crates/octo/src/main.rs` | read: `main.rs:46-140,163-200,476-534,620-660`
  - contract: `Cmd::Workspace{ New{name, cwd}, Ls{json}, Rename{ws, name}, Close{ws} }`; `New.workspace: Option<String>`; `find_workspace(&[WorkspaceInfo], &str) -> Result<WorkspaceId>` (id or unique name)
  - done: `cargo test -p octo main::tests` (new: find_workspace_by_id_or_unique_name)

## Fresh session
- [ ] 11. Try it by hand with `--session ws-test` (create, switch, spawn, close, kill-server, reattach), then run Verify
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
- [ ] 12. Write `docs/decisions/0015-workspaces.md` from `git diff` + `PLAN.md`; update `docs/architecture.md` and the `PROTOCOL_VERSION` note in ADR 0009
  - done: records shipped behavior and deviations from `PLAN.md`
