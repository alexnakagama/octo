# Tasks: detached notifications
Status: not started

- [ ] 1. Add the notifier config type and parsing
  - edit: `Cargo.toml` (add `"process"` to tokio features, line 27), `crates/octo-server/src/notify.rs` (new), `crates/octo-server/src/lib.rs` (`mod notify; pub use notify::Notifier;`)
  - read: `crates/octo/src/main.rs:201-217` (`hooks_enabled` pattern)
  - contract: `pub enum Notifier { Off, Desktop, Command(String) }` (Debug, Clone, PartialEq, Default = Desktop); `pub fn Notifier::from_env(value: Option<&str>) -> Notifier`: None, empty or whitespace-only → Desktop; off/0/false (any case) → Off; else Command
  - done: `cargo test -p octo-server --lib notify::`

- [ ] 2. Pure edge and cooldown logic
  - edit: `crates/octo-server/src/notify.rs`
  - read: `crates/octo-tui/src/app.rs:199-229` (TUI edge and cooldown to mirror), `crates/octo-protocol/src/messages.rs:43-65,96-110`
  - contract: `pub(crate) struct Watcher { last: HashMap<PaneId, AgentState>, notified: HashMap<PaneId, Instant> }`; `fn observe(&mut self, info: &PaneInfo, attached: usize, now: Instant) -> bool` returns true only on a non-Waiting→Waiting change with `attached == 0` and outside the 10 s cooldown (always records the state); `fn forget(&mut self, pane: PaneId)`; `fn resync(&mut self, panes: &[PaneInfo])` records states without notifying
  - done: `cargo test -p octo-server --lib notify::` (tests: edge only, attached suppresses, cooldown, forget, resync is quiet)

- [ ] 3. Build and run the notifier command
  - edit: `crates/octo-server/src/notify.rs`
  - read: `crates/octo-core/src/worktree.rs:284-290` (Command style)
  - contract: `fn command(n: &Notifier, info: &PaneInfo) -> Option<tokio::process::Command>`: Off → None; Desktop → `notify-send octo "<name> is waiting"` (cfg linux) / `osascript -e 'on run argv' -e 'display notification (item 2 of argv) with title (item 1 of argv)' -e 'end run' octo <body>` (cfg macos); Command → `sh -c <cmd>` + env `OCTO_NOTIFY_{PANE,NAME,STATE,TITLE,BODY}`. `async fn fire(cmd)`: null stdio, kill_on_drop, 5 s timeout, `tracing::warn!` on failure; for Desktop, NotFound warns once (AtomicBool), then stays silent
  - done: `cargo test -p octo-server --lib notify::` (test: Command variant sets env and program `sh`, via `as_std()`)

- [ ] 4. Count attached clients
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/src/lib.rs`
  - read: `crates/octo-server/src/connection.rs:15-75`, `crates/octo-server/src/lib.rs:93-102`
  - contract: `serve(engine, stream, shutdown, attached: Arc<AtomicUsize>)`; `struct AttachGuard(Arc<AtomicUsize>)` increments in `new`, decrements in `Drop`, created at the top of the `ClientKind::Attach =>` branch (line 52) and held until it returns. Control clients don't count
  - done: `cargo build -p octo-server`

- [ ] 5. Spawn the watcher task and add config (after: 2, 3, 4)
  - edit: `crates/octo-server/src/lib.rs`, `crates/octo/src/main.rs`, `crates/octo-server/tests/attach.rs` (helper only)
  - read: `crates/octo-server/src/lib.rs:24-28,49-92` (ticker/changes task pattern), `crates/octo/src/main.rs:172-198`
  - contract: `ServerConfig { .., notifier: Notifier }`. In `run`, if `notifier != Off`, spawn a task: `engine.subscribe()`; `PaneUpdated(info)` → `watcher.observe(&info, attached.load(Relaxed), Instant::now())` → `tokio::spawn(fire(cmd))`; `PaneAdded` → observe (no notify, the state isn't Waiting yet); `PaneRemoved` → forget; `Lagged` → `resync(&engine.panes())`; `Closed` → break. main.rs: `notifier: Notifier::from_env(std::env::var("OCTO_NOTIFY_CMD").ok().as_deref())`; `start_server()` in attach.rs:19 passes `Notifier::Off`
  - done: `cargo test -p octo-server --test attach`

- [ ] 6. Integration tests: notifies only while detached
  - edit: `crates/octo-server/tests/attach.rs`
  - read: `crates/octo-server/tests/attach.rs:16-70,142-177`
  - contract: helper `start_server_with(notifier: Notifier)`; test A: `Command("echo \"$OCTO_NOTIFY_NAME\" >> <tmp>/out")`, no Attach client, hook `Waiting` → poll for `out` with a 5 s deadline, containing the pane name; test B: same, but with an Attach client connected (wait for its `PaneUpdated` Waiting) → after 1 s, `out` does not exist
  - done: `cargo test -p octo-server --test attach notif`

## Fresh session
- [ ] 7. Docs: in `docs/agents.md` § Notifications (line 70), add "While detached" (`OCTO_NOTIFY_CMD` values, env vars, D-Bus caveat, restart the daemon after changing it); in `docs/architecture.md`, remove the "Nothing notifies while you're detached" limit and add a line to "Agent state"; write `docs/decisions/0007-daemon-notifications.md` from `git diff` + `PLAN.md`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`, and the docs match the shipped behavior
