# Tasks: Stay awake while agents work
Status: not started

- [ ] 1. Add the hold rule and helper command, both pure, with unit tests
  - edit: `crates/octo-server/src/awake.rs` (new), `crates/octo-server/src/lib.rs` (`mod awake; pub use awake::AwakeConfig;`) | read: `crates/octo-server/src/notify.rs:86-135,187-220`
  - contract: `pub struct AwakeConfig { pub grace: Duration }` (Debug, Clone)
  - contract: `fn wants_awake(panes: &[PaneInfo], now_ms: u64, grace: Duration) -> bool` — skips `shell`; saturating subtraction if the clock went back
  - contract: `fn helpers(desktop: Option<&str>, pid: u32) -> Vec<Command>` — preferred first, `systemd-inhibit` last; macOS only `caffeinate`
  - done: `cargo test -p octo-server --lib awake`
- [ ] 2. Hold and release the lock from a daemon task
  - edit: `crates/octo-server/src/awake.rs`, `crates/octo-server/src/lib.rs`, `crates/octo-server/tests/attach.rs` | read: `crates/octo-server/src/lib.rs:46-68,107-228`
  - contract: `struct Lock` owns the `tokio::process::Child`; `Drop` sends SIGTERM to its group, so aborting the task releases it
  - contract: `async fn stay_awake(engine: Engine, cfg: AwakeConfig)` — 5 s interval, `MissedTickBehavior::Delay`; info log on hold and release
  - contract: program not found → try the next helper; helper exits early → warn once, retry after 60 s; none found → warn once and end the task
  - contract: `ServerConfig.awake: Option<AwakeConfig>`; `None` spawns nothing; abort beside `notifications.abort()`. The 6 literals in `attach.rs` get `awake: None`
  - test: with a `sleep` command as helper, dropping `Lock` leaves no process in its group
  - done: `cargo test -p octo-server`

--- session cut: octo-server -> octo ---

- [ ] 3. Read `[awake]` and pass it to the daemon
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs` | read: `crates/octo/src/config.rs:15-65,98-175,352-392,545-580`, `crates/octo/src/main.rs:713-745`
  - contract: `Config.awake: Option<Awake>`, `Awake { grace: Duration }`; default `Some` with 30 min; `enabled = false` → `None`
  - contract: `RawAwake { enabled: Option<bool>, grace_min: Option<u32> }` with `deny_unknown_fields`
  - done: `cargo test -p octo config`
- [ ] 4. Document it
  - edit: `README.md`, `docs/architecture.md` | read: `README.md:335-385,456-462`, `docs/architecture.md:218-232`
  - contract: `[awake]` in the config example, how to turn it off, and `README.md:459` rewritten (a sleeping PC still can't answer)
  - done: `grep -n "\[awake\]" README.md`
- [ ] 5. Run Verify, then try it by hand (needs the user)
  - Set KDE's suspend timeout to its minimum, close other apps that block sleep (Firefox playing media does), and run a long agent task in `--session awake-test`
  - Check: no suspend while working; suspend after the grace (`grace_min = 1`); manual Sleep works while working; the screen turns off
  - Afterwards: `octo --session awake-test kill-server`, and restore the timeout
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`

## Fresh session
- [ ] 6. Write `docs/decisions/0090-stay-awake.md` from `git diff` + `PLAN.md`, and link it in `docs/architecture.md`
  - done: records shipped behavior, the result of task 5 and deviations from `PLAN.md`
