# Conventions

## Style

- `cargo fmt` with defaults; `cargo clippy --all-targets -- -D warnings` must pass.
- Workspace lints (root `Cargo.toml`): `unsafe_code = "forbid"`; clippy
  `unwrap_used`/`expect_used`/`dbg_macro` warn (errors under `-D warnings`).
  `clippy.toml` allows unwrap in `#[test]` functions; integration test files add
  `#![allow(clippy::unwrap_used)]` for their helpers.
- Shared dependency versions live in `[workspace.dependencies]`; crates use
  `dep.workspace = true`.
- Keep the crate dependency direction from ADR 0004. If a UI crate seems to need
  something from `octo-core`, it belongs in `octo-protocol` (as a message or type)
  instead.

## Errors

- Libraries define errors with `thiserror` (`CoreError`, `ServerError`,
  `ClientError`, `FrameError`). The `octo` binary uses `anyhow` with context.
- The daemon never panics on bad input: unknown panes, failed spawns and protocol
  violations become `ServerMsg::Error` replies or log lines.
- `octo hook` never fails loudly: it runs inside agents' hook systems, so it exits 0
  and quickly on any problem.

## Concurrency

- Lock with `crate::sync::lock` (recovers from poisoning). Never hold the engine's
  pane map lock while waiting on something slow.
- Anything blocking (PTY reads and writes, terminal input) runs on a dedicated
  thread, never on a tokio worker.
- `read_msg` is not cancel-safe: read in a dedicated task and forward through an
  mpsc channel; only cancel-safe futures go in `select!`.

## Testing

- Unit tests sit next to the code (`#[cfg(test)] mod tests`). Those of `octo-tui`'s `app`
  and `view` are in `app/tests/` and `view/tests/`, one file per part; helpers used by
  several files are in `app/tests.rs` and `view/tests.rs`. The engine's are laid out the
  same way, in `octo-core`'s `engine/tests/` and `engine/tests.rs`, and so are the phone view's,
  in `octo-server`'s `web/tests/` and `web/tests.rs`.
- Pure logic stays pure so it is cheap to test: `AgentTracker` (signals in, state
  out), `App` (events in, `Action`s out), key encoding, the vt100 widget
  (render into a `Buffer`).
- Engine tests spawn small `sh -c` scripts as stand-in agents and wait on events
  with a timeout. Never run real agent CLIs in tests.
- `crates/octo-server/tests/attach.rs` runs a real daemon on a temp socket with
  real clients.
- Manual end-to-end runs: use `--session <name>` and a scratch `XDG_RUNTIME_DIR`;
  tmux (`send-keys`, `capture-pane`) works well for driving the TUI headless.
