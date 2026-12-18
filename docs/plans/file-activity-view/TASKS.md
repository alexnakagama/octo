# Tasks: file activity view
Status: not started (start after restart-exited-agent is done)

- [ ] 1. Add the wire types and bump the protocol
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs`, plus mechanical defaults in every literal | read: `messages.rs:102-107` (Activity), `:366-412` (PaneInfo), `:518-534` (Hook), `:835-855` (test literal), `lib.rs:17-25`
  - contract: `pub struct FileTouch { pub path: String, pub at: u64 /* epoch ms */ }`; `PaneInfo.touched: Vec<FileTouch>` (newest first) and `PaneInfo.changed_files: Vec<String>`; `ClientMsg::Hook.file: Option<String>` ("A file the agent is about to change"); `PROTOCOL_VERSION += 1`
  - literals: `grep -rn "PaneInfo {$\|ClientMsg::Hook {$" crates`. Add `Vec::new()` / `file: None`, or `..` in patterns. Server dispatch can ignore `file` until task 5.
  - done: `cargo build --all-targets && cargo test -p octo-protocol`

--- session cut: protocol -> hook/core ---

- [ ] 2. Report the edited file from the hook
  - edit: `crates/octo/src/hook.rs` | read: `hook.rs:148-185` (activity, input helper), `:221` (todo_op as the pattern), `:378-392` (message), `:620` (test)
  - contract: `fn touched_file(event: &str, payload: Option<&str>) -> Option<String>`: PreToolUse only; `Edit|Write|MultiEdit` → `tool_input.file_path`, `NotebookEdit` → `notebook_path`; else `None`. In `message`, `file: touched_file(..).filter(|_| own)`.
  - tests: `pre_tool_use_reports_the_edited_file`, `read_is_not_a_touch`, `post_tool_use_reports_no_file`
  - done: `cargo test -p octo touched_file && cargo test -p octo pre_tool_use`
- [ ] 3. Record touches in the engine
  - edit: `crates/octo-core/src/touch.rs` (new), `crates/octo-core/src/engine.rs`, `crates/octo-core/src/lib.rs` | read: `engine.rs:1603-1616` (todo publish pattern), `worktree.rs:20-27` (Worktree.path), `pane.rs:42-60` (PaneState), `engine.rs:3218` (test)
  - contract (touch.rs, pure): `pub(crate) const MAX_TOUCHES: usize = 50;` `pub(crate) fn relative(path: &str, roots: &[&Path]) -> String` (first root that prefixes it; canonicalize, fall back to raw); `pub(crate) fn record(list: &mut Vec<FileTouch>, path: String, at: u64)` (move to front, dedupe, truncate).
  - engine: `pub fn touch(&self, pane: PaneId, path: &str) -> Result<(), CoreError>`. Roots are `[worktree.path, info.cwd]`. Under the pane lock, record with `now_ms()` and send `EngineEvent::PaneUpdated`. Errors with `NoSuchPane`.
  - tests: touch.rs `relative_strips_the_worktree`, `relative_keeps_outside_paths`, `record_moves_a_repeat_to_the_front`, `record_caps_the_list`; engine `touch_is_published_relative_to_the_worktree`
  - done: `cargo test -p octo-core touch`
- [ ] 4. Publish git's changed files
  - edit: `crates/octo-core/src/engine.rs`, `crates/octo-core/src/overlap.rs` | read: `engine.rs:1393-1425` (measure), `overlap.rs:10` (MAX_FILES), `engine.rs:3631` (test)
  - contract: make `MAX_FILES` `pub(crate)`. In `measure`, set `st.info.changed_files` to the first `MAX_FILES` of `files` (BTreeSet order) and set `changed = true` only if it differs.
  - test: `refresh_changes_lists_changed_files` (copy `refresh_changes_reports_each_change_once`)
  - done: `cargo test -p octo-core refresh_changes`

--- session cut: core -> server ---

- [ ] 5. Dispatch `file` in the daemon
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` | read: `connection.rs:188-203`, `attach.rs:261` (hook_todo_updates_attached_clients)
  - contract: after `todo`, `file.map_or(Ok(()), |p| engine.touch(pane, &p))`. Works with `event: None`.
  - test: `hook_file_updates_attached_clients` (PaneUpdated with `touched[0].path` relative)
  - done: `cargo test -p octo-server --test attach hook_file`

--- session cut: server -> tui ---

- [ ] 6. Build the file rows (pure)
  - edit: `crates/octo-tui/src/files.rs` (new), `crates/octo-tui/src/lib.rs` | read: `age.rs:5` (age_label), `app.rs:643` (PaneEntry)
  - contract: `pub struct FileRow { pub workspace: WorkspaceId, pub path: String, pub agents: Vec<(PaneId, Option<u64>)> /* last touch ms; None = git only */, pub last: Option<u64>, pub shared: bool }`; `pub fn rows<'a>(panes: impl IntoIterator<Item = &'a PaneInfo>, now: u64) -> Vec<FileRow>`. Skip touches older than 30 min unless the file is in `changed_files`. Order: `last` descending, then git-only rows by path. In each row, agents are newest first.
  - tests: `rows_merge_touch_and_git`, `two_agents_on_one_file_are_shared`, `same_path_in_two_workspaces_stays_apart`, `old_touches_drop_unless_changed`
  - done: `cargo test -p octo-tui files::`
- [ ] 7. Add the Files mode, key and palette entry
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/commands.rs` | read: `app.rs:138-160` (Mode), `:1896` (on_key_overview), `:2529-2545` (dispatch), `:3640`, `:3704-3709` (Overview open), `commands.rs:6`, `:66`, `:84`, `:279`
  - contract: `Mode::Files { selected: usize }`; `Command::Files`, key `'F'`, in the Agents group. `j/k/↑/↓` move, clamped to `rows.len()`; Enter focuses `agents[0].0` and returns to Normal; `Esc/q/F` close. Mouse is taken like Help (`app.rs:4852`).
  - tests: `files_view_moves_and_enter_focuses` (copy `overview_moves_and_enter_focuses` `app.rs:5318`); `keys_are_unique` and `every_command_is_listed_once` still pass
  - done: `cargo test -p octo-tui files_view && cargo test -p octo-tui commands`
- [ ] 8. Draw the overlay
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:640-672` (overlay calls), `:820-832` (fade list), `:870` (overlay_block), `:3035-3100` (draw_overview / list), `:3136` (overlap_warning colors)
  - contract: `fn draw_files(f, app, selected)`. Each row shows `path` (left-clipped), agent names with their state colour, and `age_label` (or `changed` for git-only). Shared rows get a `⚠` in the warning colour; the selected row is highlighted. Sections are headed by workspace name only if there are more than one. With no rows: "No files changed yet". Add `Mode::Files` to the fade list.
  - tests: `draws_the_file_view`, `file_view_marks_shared_files`, `file_view_empty_state` (copy `draws_the_overview` `view.rs:4568`)
  - done: `cargo test -p octo-tui file_view`

## Fresh session
- [ ] 9. Write `docs/decisions/0077-file-activity-view.md` (number after restart's ADR) from `git diff` + `PLAN.md`, and add a README Features line under "Watching agents"
  - done: records shipped behavior and deviations; Verify passes (`cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`)
