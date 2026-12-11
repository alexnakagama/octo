# Tasks: session restore
Status: not started

- [ ] 1. Protocol: hook session id, `restored` flag, state path, version bump
  - edit: `octo-protocol/src/messages.rs`, `octo-protocol/src/lib.rs:16`, `octo-protocol/src/paths.rs` (+ one-line caller fixes in `octo-server/src/connection.rs:131`, `octo/src/hook.rs:32-`)
  - contract: `ClientMsg::Hook { pane, event, session: Option<String> }`; `PaneInfo.restored: bool`; `PROTOCOL_VERSION = 4`; `pub fn state_path(session: &str) -> PathBuf` ($XDG_STATE_HOME/octo/<session>.panes.json, fallback ~/.local/state/octo)
  - done: `cargo build && cargo test -p octo-protocol`

- [ ] 2. Manifest types + atomic load/save in core
  - edit: `octo-core/src/manifest.rs` (new), `octo-core/src/lib.rs`, `octo-core/Cargo.toml` (serde, serde_json)
  - contract: `Manifest { version: u32, repos: Vec<PathBuf>, panes: Vec<SavedPane> }`; `SavedPane { name, profile, command: Vec<String>, cwd: Option<String>, worktree: Option<SavedWorktree>, agent_session: Option<String> }`; `SavedWorktree { repo, path, branch, base, base_branch: Option<String> }`; `load(&Path) -> Result<Manifest, ManifestError>` (missing → empty; wrong version → `ManifestError::Version`); `save(&Path, &Manifest) -> io::Result<()>` (create dir 0700, tmp+rename)
  - done: `cargo test -p octo-core manifest`

- [ ] 3. Worktree reattach + orphan listing
  - edit: `octo-core/src/worktree.rs` | read: `octo-core/src/worktree.rs:17-60`, `:327-345`
  - contract: `pub(crate) fn reattach(saved: &SavedWorktree) -> Result<Worktree, WorktreeError>` — dir present+listed → reuse; dir gone, branch present → `git worktree add <path> <branch>`; branch gone → error. `pub(crate) fn orphans(repo: &Path, known: &[PathBuf]) -> Result<Vec<Worktree>, WorktreeError>` — from `git worktree list --porcelain`, only under `WORKTREE_DIR`, base via merge-base with HEAD
  - done: `cargo test -p octo-core worktree`

- [ ] 4. Engine tracks profile + agent session; resume args
  - edit: `octo-core/src/engine.rs`, `octo-core/src/pane.rs`, `octo-core/src/profile.rs` | read: `engine.rs:136-255`, `:392-400`, `:436-455`
  - contract: pane keeps `profile: String`, `agent_session: Option<String>` (in `PaneState`); `Engine::hook(&self, pane, event, session: Option<String>)` stores it and emits `PaneUpdated` only if it changed; `profile::resume_args(hooks: AgentHooks, session: &str) -> Vec<String>` (`["--resume", id]` for Claude, empty otherwise); update caller `connection.rs:131`
  - done: `cargo test -p octo-core profile && cargo test -p octo-core hook`

- [ ] 5. Engine save/restore API (after: 2, 3, 4)
  - edit: `octo-core/src/engine.rs` | read: `engine.rs:296-310`, `:415-420`, tests `:471`, `:608`, `:668`
  - contract: `Engine::saved(&self) -> Vec<SavedPane>`; `Engine::restore(&self, p: &SavedPane) -> Result<PaneId, CoreError>` (reattach worktree, add resume args if session, `info.restored = true`); `Engine::restore_orphans(&self, repos: &[PathBuf], known: &[PathBuf]) -> Vec<Result<PaneId, CoreError>>` (shell panes)
  - done: `cargo test -p octo-core restore` (test: spawn in worktree → shutdown → restore on a new Engine → same path/branch, `restored`)

--- session cut: core -> server/cli ---

- [ ] 6. Server: restore at startup, persist on change
  - edit: `octo-server/src/lib.rs`, `octo-server/tests/attach.rs` | read: `lib.rs:56-140`, `attach.rs:16-40`, `:255-300`
  - contract: `ServerConfig.state_path: Option<PathBuf>`; after bind + `Engine::new`: load → `restore` each (log failures) → `restore_orphans`; then save task on `EngineEvent` pane changes (coalesce, `spawn_blocking`, merge `repos`); abort it before `engine.shutdown()`
  - done: `cargo test -p octo-server --test attach restore` (start → spawn → shutdown → start same state path → pane listed, `restored`)

- [ ] 7. `octo hook` sends Claude's session id
  - edit: `octo/src/hook.rs`, `octo/Cargo.toml` (serde_json) | read: `hook.rs:17-45`
  - contract: `fn session_id(payload: &str) -> Option<String>`; read stdin only if not a TTY, ≤64 KiB, ≤200 ms; any failure → `None`, never an error exit
  - done: `cargo test -p octo hook`

- [ ] 8. CLI wiring: state path, `kill-server --forget`
  - edit: `octo/src/main.rs` | read: `main.rs:78-80`, `:172-200`, `:254-290`
  - contract: `server()` passes `Some(paths::state_path(session))`; `KillServer { forget: bool }` removes the state file after the daemon stops (missing file is fine)
  - done: `cargo build -p octo && cargo run -p octo -- kill-server --help`

- [ ] 9. TUI: mark restored panes
  - edit: `octo-tui/src/view.rs` | read: `view.rs:82-112`, `:136-160`
  - contract: sidebar and pane header show `↻` before the name when `info.restored`
  - done: `cargo test -p octo-tui`

- [ ] 10. Manual check + Verify
  - done: `--session restore-test`: spawn claude in a worktree, send a prompt, `kill-server`, reattach → same branch, conversation resumed; then `kill-server --forget`; full Verify from CLAUDE.md

## Fresh session
- [ ] 11. Write `docs/decisions/0008-session-restore.md`; update `docs/architecture.md` (data flow + remove the kill-server known limit) and `docs/agents.md` (resume, stdin payload)
  - done: records shipped behavior and deviations from `PLAN.md`
