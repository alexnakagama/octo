# Tasks: git worktree per agent
Status: not started

- [ ] 1. Extend the protocol and bump its version
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` | read: `crates/octo-protocol/src/messages.rs:85-119`, `crates/octo-protocol/src/lib.rs:16`
  - contract: `SpawnRequest.worktree: bool` (false in `SpawnRequest::profile`); `PaneInfo.branch: Option<String>`; `ServerMsg::Notice { message: String }`; `PROTOCOL_VERSION = 2`. Fix every struct literal the compiler flags (core, tui tests, server test `crates/octo-server/tests/attach.rs:35`).
  - done: `cargo build --all-targets && cargo test -p octo-protocol`

--- session cut: protocol -> core ---

- [ ] 2. Add a pure worktree module (create)
  - edit: `crates/octo-core/src/worktree.rs` (new), `crates/octo-core/src/lib.rs`, `crates/octo-core/Cargo.toml` (dev-dep `tempfile.workspace = true`) | read: `crates/octo-core/src/engine.rs:60-72`
  - contract: `pub(crate) struct Worktree { repo: PathBuf, path: PathBuf, branch: String, base: String }`; `pub(crate) fn create(cwd: &Path, name: &str) -> Result<Worktree, WorktreeError>`: toplevel via `git -C cwd rev-parse --show-toplevel`, base = `rev-parse HEAD`, unique slug (`-2`, `-3`… when path or branch exists), `git worktree add -b octo/<slug> <path> <base>`, add `.octo/` to `<git-common-dir>/info/exclude` only if missing. Not a repo / no commits → a `WorktreeError` with git's stderr.
  - done: `cargo test -p octo-core worktree::tests::create`

- [ ] 3. Add worktree cleanup
  - edit: `crates/octo-core/src/worktree.rs`
  - contract: `pub(crate) fn cleanup(wt: &Worktree) -> Cleanup` where `enum Cleanup { Removed, RemovedKeptBranch, KeptDirty }`. Steps: `git worktree remove <path>` (never `--force`) → on failure `KeptDirty`; then `rev-list --count base..branch` > 0 → `RemovedKeptBranch`, otherwise `git branch -D` → `Removed`. Tests: clean, untracked file, new commit.
  - done: `cargo test -p octo-core worktree::tests::cleanup`

- [ ] 4. Wire worktrees into Engine spawn and close
  - edit: `crates/octo-core/src/engine.rs`, `crates/octo-core/src/pane.rs` | read: `crates/octo-core/src/engine.rs:124-210`, `:250-259`, `crates/octo-core/src/pane.rs:52`
  - contract: `CoreError::Worktree(String)`. In `spawn`, if `req.worktree`: `create(req.cwd or process cwd, name)`, run the PTY in `wt.path`, `PaneInfo.cwd = wt.path`, `branch = Some(wt.branch)`, store `Option<Worktree>` on `Pane`. If the PTY spawn fails after the worktree was created → `cleanup` before returning the error. `close` now returns `Result<Option<String>, CoreError>`: kill first, then cleanup, then a notice for `RemovedKeptBranch` ("kept branch octo/x (has commits)") and `KeptDirty` ("kept worktree <path> (uncommitted changes)").
  - done: `cargo test -p octo-core engine::tests`

--- session cut: core -> server/clients ---

- [ ] 5. Send close notices from the server
  - edit: `crates/octo-server/src/connection.rs` | read: `crates/octo-server/src/connection.rs:87-115`
  - contract: `ClientMsg::Close` → `Ok(Some(m))` → `ServerMsg::Notice { message: m }`, `Ok(None)` → `ServerMsg::Ok`. Add an integration test: spawn with `worktree: true` in a temp repo, check `PaneInfo.branch`, close → `Ok`.
  - done: `cargo test -p octo-server --test attach`

- [ ] 6. Add the TUI toggle and display
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/app.rs:38-46`, `:460-488`, `:529-541`, `:228-236`; `crates/octo-tui/src/view.rs:150-160`, `:255-290`
  - contract: `Mode::Spawn { selected, worktree: bool }`; `w` toggles it, and the spawn menu shows `[w] worktree: on/off`; the chosen request carries `worktree`. `ServerMsg::Notice` → `set_flash`. Sidebar shows `branch` (or cwd if none). Tests: toggle → `req.worktree == true`; Notice sets flash.
  - done: `cargo test -p octo-tui app::tests`

- [ ] 7. Add the CLI flag
  - edit: `crates/octo/src/main.rs` | read: `crates/octo/src/main.rs:50-60`, `:106-112`, `:184-205`
  - contract: `octo new --worktree [profile] [-- cmd]` → `SpawnRequest.worktree = true`; `new_pane` also prints `ServerMsg::Error` text unchanged.
  - done: `cargo build -p octo && cargo run -p octo -- new --help | grep worktree`

- [ ] 8. Check it by hand, then run Verify
  - done: in a scratch repo, `octo --session wt new --worktree shell`, `git worktree list` shows `.octo/worktrees/shell`; close the pane in the TUI → it's gone; repeat with a dirty file → flash + kept; `octo --session wt kill-server`. Then `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`

## Fresh session
- [ ] 9. Write `docs/decisions/0005-worktree-per-agent.md` from `git diff` + `PLAN.md`; update `docs/architecture.md` (Crates table: `worktree.rs`; Known limits: remove "Git worktree per agent: not started", note that kill-server leaves worktrees)
  - done: records the shipped behavior and any deviations from `PLAN.md`
