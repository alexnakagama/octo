# Tasks: Workspace folder
Status: not started

- [ ] 1. Share the worktree path rule with the client
  - edit: `crates/octo-protocol/src/paths.rs`, `crates/octo-core/src/worktree.rs` (line 15) | read: `worktree.rs:143-146,647-660`
  - contract: `pub const WORKTREE_DIR: &str = ".octo/worktrees"` moves to `octo_protocol::paths`; `pub fn main_repo(path: &str) -> &str` — cuts at `/.octo/worktrees/`, else unchanged
  - done: `cargo test -p octo-protocol paths && cargo test -p octo-core worktree::tests`
- [ ] 2. Add the folder helpers
  - edit: `crates/octo-core/src/folder.rs` (new), `crates/octo-core/src/lib.rs`
  - contract: `pub(crate) fn live(pid: u32) -> Option<PathBuf>` — `read_link`, `None` on any failure; `pub(crate) fn project(dir: &Path) -> Option<PathBuf>` — nearest `.git` directory, else nearest `.git` file
  - test: own pid, subfolder of a repo, linked worktree under `.octo/worktrees`, no repo
  - done: `cargo test -p octo-core folder::tests`
- [ ] 3. Follow each shell's folder (after: 2)
  - edit: `crates/octo-core/src/{pane,engine}.rs`, `crates/octo-protocol/src/messages.rs` (doc of `PaneInfo.cwd`) | read: `pane.rs:27-42,68-118`, `engine.rs:926-960,1003-1013,1197-1202,1448-1470`
  - contract: `Pane.pid: Option<u32>` from `child.process_id()`; `fn refresh_folders(&self)` called by `tick`: shells that haven't exited; on a changed link that `is_dir`, set `info.cwd` and send one `PaneUpdated`, locking as `measure` does
  - test: spawn `SpawnRequest::profile("shell")`, write `cd <tempdir>\r`, tick until `cwd` matches (canonicalized); `saved()` has it; an agent pane's `cwd` stays; `#[cfg(target_os = "linux")]`
  - done: `cargo test -p octo-core engine::tests::shell_folder`
- [ ] 4. Refuse to start in a missing folder
  - edit: `crates/octo-core/src/engine.rs` | read: `engine.rs:87-111,281-312,1337-1372`
  - contract: `CoreError::NoSuchFolder(String)`, "no such folder: …"; `spawn` checks the resolved cwd before creating a worktree — `restore` doesn't check, so a session still comes back
  - done: `cargo test -p octo-core engine::tests::spawn_`
- [ ] 5. Name workspaces after their project (after: 3)
  - edit: `crates/octo-core/src/{engine,manifest}.rs` | read: `engine.rs:113-205,326-383,1399-1425`, `manifest.rs:36-41,100-110,165-180`
  - contract: `Inner.auto_named: Mutex<BTreeSet<WorkspaceId>>`, locked after `workspaces` and before `panes`; filled by `create_workspace` without a name; cleared by `close_workspace`, and by `rename_workspace` if the name differs
  - contract: `SavedWorkspace.auto_named: bool` with `#[serde(default)]`; a name already taken gets `-2`, `-3`…; sends `WorkspaceUpdated` only on a change; never called with `panes` or a pane state locked
  - test: named on `cd` and on first start, renamed by the user stays, `main` stays, duplicate, save and restore
  - done: `cargo test -p octo-core engine::tests::workspace_name && cargo test -p octo-core manifest::tests`

--- session cut: core -> tui ---

- [ ] 6. Add the folder to the form's state
  - edit: `crates/octo-tui/src/spawn.rs`, and the `SpawnForm::new` callers `app.rs:3108,3640,3874,3967`, `view.rs:2878` | read: `spawn.rs:14-131,155-175`
  - contract: `Field::Folder` between `Name` and `Worktree`; `SpawnForm.folder: Option<String>` (`None` until edited) and `default_folder: Option<String>`; `SpawnForm::new(profile, worktree, split, default_folder)`
  - contract: `fn folder(&self, home: Option<&str>) -> Option<String>` — blank is the default, `~` expands, relative joins the default; `fn clear_field(&mut self)` empties the folder or name; a paste into the folder is flattened
  - done: `cargo test -p octo-tui spawn::tests`
- [ ] 7. Choose the default folder and send it (after: 1, 6)
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:1308-1321,3100-3111,3275-3297,3332-3392,3438-3462,3870-3884,3956-4014`
  - contract: `fn default_folder(&self) -> Option<String>` — focused pane's `cwd` (`paths::main_repo` if it has a `branch`), workspace `cwd`, `App.cwd`; `spawn_request` always sends `form.folder(..)`
  - contract: Ctrl-U runs `clear_field`; Ctrl-N keeps the folder; `reopen_spawn` treats an edited folder as not blank
  - test: shell's folder wins over the workspace's, agent in a worktree gives its repo, empty workspace, edited folder, failed start keeps it
  - done: `cargo test -p octo-tui app::tests::spawn_`
- [ ] 8. Draw the folder field (after: 6)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:2143-2256,2993-3038`
  - contract: a `folder` row after `name`: the default muted, an edited one plain with the cursor, cut on the left by `fit`, the home directory as `~`; when short it is dropped after `Name` and before `Agent`
  - done: `cargo test -p octo-tui view::tests::draws_the_spawn_dialog`
- [ ] 9. Try the original case by hand: start from `~` (after: 3-8)
  - done: with `cargo run --manifest-path <repo>/Cargo.toml -p octo -- --session folder`: `Ctrl-B C`, start a shell, `cd` to a repo, and `Ctrl-B c` shows that repo; the agent starts there, also with a worktree; the workspace has the repo's name; after `kill-server` and a restart the shell is back in it. Then `kill-server` again and run Verify from `CLAUDE.md`

## Fresh session
- [ ] 10. Write `docs/decisions/0038-workspace-folder.md` from `git diff` + `PLAN.md`; mark 0015 and 0034 as amended; update `docs/agents.md` (form at 97, workspaces at 400-412), `docs/architecture.md` and README Features
  - done: records shipped behavior and deviations from `PLAN.md`
