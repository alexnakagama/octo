# Tasks: scripting (wait, capture, diff, ls --json)
Status: not started

- [ ] 1. Add the wait and capture messages to the protocol, and bump the version
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs:16` | read: `crates/octo-protocol/src/messages.rs:49-75,163-254`
  - contract: `enum WaitFor { Working, Waiting, Idle, Exited }` + `fn matches(&self, &AgentState) -> bool`; `ClientMsg::Wait { pane: PaneId, until: Vec<WaitFor>, change: bool }`; `ClientMsg::Capture { pane: PaneId, scrollback: bool }`; `ServerMsg::Waited(PaneInfo)`; `ServerMsg::Captured { pane: PaneId, text: String }`; `PROTOCOL_VERSION = 7`
  - done: `cargo test -p octo-protocol`

- [ ] 2. Add a plain-text screen capture to the engine
  - edit: `crates/octo-core/src/term.rs`, `crates/octo-core/src/pane.rs`, `crates/octo-core/src/engine.rs` | read: `crates/octo-core/src/term.rs:124-157` (follow `history_formatted`'s scroll-a-copy pattern, using `rows` instead of `rows_formatted`), `crates/octo-core/src/engine.rs:143-147`
  - contract: `Emulator::text(&self, scrollback: bool) -> String` (history first, trailing blank rows trimmed); `Engine::capture(&self, pane: PaneId, scrollback: bool) -> Option<String>`, which takes the text under the pane lock
  - done: `cargo test -p octo-core capture`

- [ ] 3. Write the pure wait matcher
  - edit: `crates/octo-server/src/wait.rs` (new), `crates/octo-server/src/lib.rs` (mod)
  - contract: `struct Waiter { until: Vec<WaitFor>, initial: AgentState, need_change: bool, changed: bool }`; `Waiter::new(until, change, initial)`; `observe(&mut self, &AgentState) -> Outcome` with `Outcome { Pending, Reached, Exited }`. `Exited` means the pane exited but exited was not a target. With `change`, `Reached` only comes after a state differing from `initial` has been seen.
  - done: `cargo test -p octo-server wait::`

- [ ] 4. Handle Wait and Capture on Control connections (after: 1-3)
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` | read: `crates/octo-server/src/connection.rs:45-53,106-160,190-217`, `crates/octo-server/tests/attach.rs:17-80,197-240`
  - contract: in the Control loop, `ClientMsg::Wait` → `async fn wait(engine, pane, until, change, &shutdown) -> ServerMsg`. It calls `subscribe()` first, then `panes()`, then loops on `PaneUpdated` for that pane. `Lagged` means re-read `panes()`. `PaneRemoved` or an unknown pane gives `Error`. Shutdown gives `Error("server shutting down")`. On `Exited` without a target it replies `Waited(info)`, and the client maps that to code 3. `Capture` goes in `handle()` and gives `Captured`, or `Error` for an unknown pane.
  - done: `cargo test -p octo-server --test attach wait_ capture_` (new tests: `wait_returns_when_hook_sets_waiting`, `wait_change_ignores_initial_state`, `wait_errors_when_pane_closes`, `capture_returns_screen_text`)

--- session cut: server -> cli ---

- [ ] 5. Add `octo wait` (after: 4)
  - edit: `crates/octo/src/main.rs` | read: `crates/octo/src/main.rs:45-100,103-175,325-359`
  - contract: `Cmd::Wait { pane: String, until: String = "waiting,idle", change: bool, timeout: Option<String> }`; `parse_until(&str) -> Result<Vec<WaitFor>>`; `parse_timeout(&str) -> Result<Duration>` (`N`, `Ns`, `Nm`, `Nh`). `run` must return an exit code: change `run` to return `Result<ExitCode>`, or have wait return a code that `main` (:103-126) passes through. Codes: 0 reached, 1 error/closed, 2 timeout, 3 exited (not a target). Prints `<name>: <state label>`.
  - done: `cargo test -p octo --bin octo parse_`

- [ ] 6. Add `octo capture` and `octo diff`
  - edit: `crates/octo/src/main.rs` | read: `crates/octo/src/main.rs:343-372`
  - contract: `Cmd::Capture { pane, lines: Option<usize>, scrollback: bool }` prints `text` (with `--lines`, only the last N lines); `Cmd::Diff { pane }` prints `ServerMsg::Diff.text`, and if `truncated`, a note on stderr. Both connect with `ClientKind::Control` and never autostart, like `send`.
  - done: `cargo test -p octo --bin octo last_lines`

- [ ] 7. Add `octo ls --json`
  - edit: `crates/octo/src/main.rs` | read: `crates/octo/src/main.rs:303-323`
  - contract: `Cmd::Ls { json: bool }`; prints `serde_json::to_string_pretty(&welcome.panes)`. When no server is running, prints `[]` and exits 0.
  - done: `cargo test -p octo --bin octo && cargo run -p octo -- --session plan-test ls --json`

## Fresh session
- [ ] 8. Write `docs/decisions/0012-scripting.md` from `git diff` and `PLAN.md`. Update `docs/architecture.md` (the CLI row in the crate table, a "Scripting" note under Data flow, and the ADR list) and add a scripting example section to `docs/agents.md`.
  - done: the docs record the shipped behaviour (exit codes, `--change`, the leaked-waiter limit), and Verify passes: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
