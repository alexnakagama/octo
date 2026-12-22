# Tasks: remote sessions
Status: not started

- [ ] 1. Make `Connection` independent of `UnixStream`
  - edit: `crates/octo-client/src/lib.rs` | read: `crates/octo-client/src/lib.rs:45-171`
  - contract: `MsgReader { io: Box<dyn AsyncRead + Send + Unpin>, child: Option<tokio::process::Child> }`, `MsgWriter(Box<dyn AsyncWrite + Send + Unpin>)`; `async fn handshake(reader, writer, kind) -> Result<(Connection, Welcome), ClientError>` shared with `connect`; public signatures unchanged
  - done: `cargo test -p octo-client && cargo test -p octo-server --test attach rejects_protocol_mismatch`
- [ ] 2. Add the ssh transport
  - edit: `crates/octo-client/src/remote.rs` (new), `crates/octo-client/src/lib.rs` | read: `crates/octo-tui/src/clipboard.rs:63-75`
  - contract: `pub struct Remote { pub program: OsString, pub host: String, pub session: String }`; `pub fn command(&self, args: &[String], batch: bool) -> tokio::process::Command` — `-T`, `ServerAliveInterval=5`, `ServerAliveCountMax=3`, `BatchMode=yes` if `batch`, then `-- host <remote command>`
  - contract: `fn remote_command(session: &str, args: &[String]) -> String` = `exec $SHELL -lc '<exec env PATH=… OCTO_SESSION=… octo args>'`, every value single-quoted (test quotes, spaces, `$`)
  - contract: `pub async fn connect(&self, kind: ClientKind, start: bool, batch: bool) -> Result<(Connection, Welcome, RemoteInfo), ClientError>`; `pub struct RemoteInfo { pub version: String, pub home: String }`; child has `kill_on_drop` and piped stderr, drained, last line kept
  - contract: preamble `octo-proxy/1 ok <version> <home>` | `octo-proxy/1 not-running` | `octo-proxy/1 error <message>`; skip at most 64 KiB before it, and read no byte past its newline
  - contract: new `ClientError::{Ssh(String), RemoteMissing, RemoteTooOld}`; `not-running` → `NotRunning`; no preamble: exit 127 → `RemoteMissing`, 255 → `Ssh(stderr)`, else `RemoteTooOld`; reject an empty host or one starting with `-`
  - done: `cargo test -p octo-client remote` (fake `ssh` scripts in a tempdir)

--- session cut: octo-client -> octo binary ---

- [ ] 3. Add the hidden `octo proxy [--start]` command
  - edit: `crates/octo/src/proxy.rs` (new), `crates/octo/src/main.rs`, `Cargo.toml` (tokio `io-std`) | read: `crates/octo/src/main.rs:233-310`, `crates/octo/src/main.rs:460-470`
  - contract: `pub async fn run(socket: &Path, start: impl FnOnce() -> io::Result<()>) -> Result<()>` (`--start` picks the closure) — preamble, then copy both ways; exit when either side closes, even with stdin still open; skip config loading as `Hook` does
  - done: `cargo test -p octo proxy`
- [ ] 4. Add `--host`: attach over ssh, forward the rest (after: 3)
  - edit: `crates/octo/src/main.rs` | read: `crates/octo/src/main.rs:30-83`, `crates/octo/src/main.rs:233-310`, `crates/octo/src/main.rs:472-506`
  - contract: global `--host <HOST>` in `Cli`; refused for `server`, `hook`, `statusline`, `proxy`; `fn forwarded_args(args: impl Iterator<Item = String>) -> Vec<String>` drops `--host x` / `--host=x` before the first `--`; ssh's exit code is returned
  - contract: `New` gets `--cwd <DIR>`, else `current_dir()`; remote attach uses `RemoteInfo.home` as `TuiOptions.cwd`
  - contract: errors name the host and the fix: install command for `RemoteMissing`; both versions plus `octo --host <h> kill-server` for a mismatch
  - done: `cargo test -p octo host`
- [ ] 5. End-to-end test with a fake `ssh` (after: 4)
  - edit: `crates/octo/tests/remote.rs` (new) | read: `crates/octo-server/tests/attach.rs:20-135`
  - contract: real binary via `CARGO_BIN_EXE_octo`, private `XDG_RUNTIME_DIR`/`XDG_STATE_HOME`/`XDG_CONFIG_HOME`/`HOME`; covers not-running, start + Welcome + snapshot, and `ls` forwarded through a fake `ssh` on `PATH`; always stops its daemon
  - done: `cargo test -p octo --test remote`

--- session cut: octo binary -> octo-tui ---

- [ ] 6. Teach `App` to go offline and resync
  - edit: `crates/octo-tui/src/app.rs` | read: `crates/octo-tui/src/app.rs:757-957`, `crates/octo-tui/src/app.rs:1427-1583`, `crates/octo-tui/src/app.rs:2764-2835`
  - contract: `pub offline: Option<String>` (why); `pub fn go_offline(&mut self, why: String)`; while set, `on_key` acts only on prefix then `d` in any mode, and paste and mouse do nothing
  - contract: `pub fn resync(&mut self, welcome: Welcome)` — applies workspaces, then `Panes`, then `WorkspaceRemoved` for missing ones; clears `sent_sizes`, `sent_default`, `pending_*`, `sent_spawns`; closes a loading issue picker; keeps splits, focus, `drafts`, `viewed`
  - contract: `pub host: Option<String>`; `home` settable from outside, so `~` means the remote home
  - done: `cargo test -p octo-tui offline && cargo test -p octo-tui resync`
- [ ] 7. Reconnect in the run loop (after: 6)
  - edit: `crates/octo-tui/src/lib.rs`, `crates/octo/src/main.rs` | read: `crates/octo-tui/src/lib.rs:72-269`
  - contract: `TuiOptions.remote: Option<RemoteOptions { host: String, home: String, reconnect: Reconnect }>`; `Reconnect = Box<dyn Fn() -> Pin<Box<dyn Future<Output = Result<(Connection, Welcome), ClientError>> + Send>> + Send>`
  - contract: on EOF or send error with `remote` set: offline, drop every `Action::Send`, retry in a task after 1, 2, 4, 8, then every 10 s (each try capped at 15 s); `NotRunning` → `Exit::ServerClosed`; `Rejected`, `RemoteMissing`, `RemoteTooOld` → new `Exit::Refused(String)`; local sessions behave as before
  - done: `cargo test -p octo-tui reconnect` (backoff and error sorting as pure functions)
- [ ] 8. Show the host and the offline state
  - edit: `crates/octo-tui/src/status.rs` | read: `crates/octo-tui/src/status.rs:214-300`, `crates/octo-tui/src/status.rs:1035-1066`
  - contract: `@devbox` badge when remote; offline replaces it with `reconnecting to devbox… · C-b d detaches` in the warning color, using the configured prefix; the `kill-server` notice includes `--host`
  - done: `cargo test -p octo-tui status`

## Fresh session
- [ ] 9. Try it against a real SSH host; ask the user which one
  - done: attach, drop the network 30 s, reconnect with splits intact; agents survive the last logout; `claude` is found by a daemon started over ssh; findings go in the ADR
- [ ] 10. Write `docs/decisions/0089-remote-sessions.md` from `git diff` + `PLAN.md`; update `README.md` (usage, remote install, linger, limits) and `docs/architecture.md`
  - done: records shipped behavior and deviations from `PLAN.md`; Verify from `CLAUDE.md` passes
