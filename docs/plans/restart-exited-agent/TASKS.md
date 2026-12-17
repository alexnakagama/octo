# Tasks: restart / resume an exited agent
Status: not started

- [ ] 1. Add the protocol message and bump the version
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` | read: `messages.rs:505-512` (Close), `lib.rs:17`
  - contract: `ClientMsg::Restart { pane: PaneId, fresh: bool }` (doc: "Start an exited pane's command again in place; `fresh` skips resuming"); `PROTOCOL_VERSION = 28`
  - done: `cargo test -p octo-protocol`

--- session cut: protocol -> core ---

- [ ] 2. Make `start_pane` and `restore` able to reuse an id and seq
  - edit: `crates/octo-core/src/engine.rs` | read: `engine.rs:571-605` (restore), `:668-700` (start_pane), `:777-779`, `crates/octo-core/src/pane.rs:42-47`
  - contract: `struct Reuse { id: PaneId, seq: u64 }`; `start_pane(.., restoring, reuse: Option<Reuse>)` uses `reuse.id` instead of `next_id` and starts `PaneState.seq` at `reuse.seq + 1`; `fn restore_into(&self, saved, workspace, reuse: Option<Reuse>)`; public `restore` = `restore_into(.., None)`
  - done: `cargo test -p octo-core restore`
- [ ] 3. Add `Engine::restart` and the in-place resume fallback (after: 2)
  - edit: `crates/octo-core/src/engine.rs` | read: `engine.rs:517-531` (SavedPane from live pane; extract `fn saved_pane(&self, pane: &Pane, index) -> SavedPane`), `:633-665` (watch_resume), `:1368-1377` (remove), `:179-190` (CoreError)
  - contract: `pub fn restart(&self, pane: PaneId, fresh: bool) -> Result<(), CoreError>`. It errors `NoSuchPane`, or `NotExited(PaneId)` unless the state is `Exited`. It takes the pane out of `inner.panes` and `inner.usage` with no `PaneRemoved`, clears `agent_session` if `fresh`, and calls `restore_into(saved, workspace, Some(Reuse{id, seq}))`. If the spawn fails, it puts the old `Arc<Pane>` back. `watch_resume` takes `Reuse` and, on failure, restarts fresh under the same id; it bails out if `spawned_at` changed.
  - tests (copy `restore_resumes_the_conversation` `engine.rs:3991` and helper `saved_claude` ~`:3973`): `restart_keeps_id_name_and_worktree`, `restart_resumes_the_conversation`, `restart_fresh_skips_resume`, `restart_refuses_a_running_pane`, `failed_resume_restarts_in_place`, `restart_continues_seq`
  - done: `cargo test -p octo-core restart`

--- session cut: core -> server/cli ---

- [ ] 4. Dispatch `Restart` in the daemon
  - edit: `crates/octo-server/src/connection.rs` | read: `connection.rs:176-184` (Close arm)
  - contract: `ClientMsg::Restart { pane, fresh }` → `engine.restart(pane, fresh)` → `ServerMsg::Ok`, or `ServerMsg::Error { message }` on error
  - done: `cargo test -p octo-server --test attach restart` (add a test that spawns `sh -c 'exit 3'`, waits for Exited, restarts, and sees `PaneAdded` with the same id and then a `Snapshot`)
- [ ] 5. Add the `octo restart <pane> [--fresh]` command
  - edit: `crates/octo/src/main.rs` | read: `main.rs:49-60` (Cmd), `:130-136` (Diff variant), `:248` (dispatch), `:334-350` (`diff` fn as the pattern), `:728` (`find_pane`)
  - contract: it prints nothing on success; on error it exits non-zero with the server's message
  - done: `cargo test -p octo find_pane`, then try it by hand with `--session restart-test`

--- session cut: server -> tui ---

- [ ] 6. Add the restart keys and the exit card hint
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` | read: `view.rs:514-550` (exit_card_lines, hint at :546), `view.rs:1862-1872` (card condition), `app.rs:2510-2560` (on_key, normal-mode forwarding)
  - contract: share the card condition as `fn shows_exit_card(app, id) -> bool` (exited, no selection, no search, not scrolled, tile ≥ EXIT_CARD_MIN; the tile size is the last drawn one). In Normal mode on the focused pane when it holds: `r` → `Action::Send(ClientMsg::Restart{pane, fresh:false})`, `R` → `fresh:true`; other keys behave as before. The hint becomes `r resume · R fresh · {prefix} x close`. Non-Claude profiles show `r restart`.
  - done: `cargo test -p octo-tui exit_card`
- [ ] 7. Add a palette entry and help (after: 6)
  - edit: `crates/octo-tui/src/commands.rs`, `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/help.rs` | read: `commands.rs:3-38`, `:63-80` (GROUPS, Agents), `:159-195` (key map: prefix `r` is taken), `app.rs:3622` (run_command), `help.rs:13-36`
  - contract: `Command::Restart` has label "Restart agent", is in the Agents group, and appears in the palette only. If `key()` must return a char, pick a free one (`k`). `run_command` sends `Restart{fresh:false}` for the focused pane, or flashes "only an exited agent can restart" if it isn't exited. Help lists `r` / `R` under the exited pane keys.
  - done: `cargo test -p octo-tui palette && cargo test -p octo-tui help`

## Fresh session
- [ ] 8. Run Verify, then write `docs/decisions/0076-restart-exited-agent.md` from `git diff` and `PLAN.md`; update the README (Keys, Command line, Features → "Restart or resume an exited agent")
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`; the ADR records shipped behaviour and deviations from the plan
