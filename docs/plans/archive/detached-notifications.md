Status: done 2026-12-11
# Detached notifications
**Goal:** when a pane changes to `Waiting` and no client is attached, the daemon runs a
desktop notifier (or a command you configure), so agents blocked while you're
detached don't go unnoticed. **ADR:** 0007

## Decisions
- Daemon notifies only when **0 Attach clients** are connected. An attached TUI already
  notifies for unfocused panes (`octo-tui/src/app.rs:199-229`), so there are no duplicates
  and no new protocol message for focus.
- **Waiting only**, edge-triggered, with a 10 s cooldown per pane (same rules as the TUI's
  `NOTIFY_COOLDOWN`).
- Logic lives in **octo-server** (new `notify.rs`), built on the existing
  `EngineEvent::PaneUpdated`. octo-core is untouched: it stays unaware of clients.
- Config is the env var `OCTO_NOTIFY_CMD`, read in `crates/octo/src/main.rs` like
  `OCTO_AGENT_HOOKS`: unset or empty → built-in desktop notifier; `off`/`0`/`false` →
  disabled; anything else → run via `sh -c` with env vars `OCTO_NOTIFY_PANE`,
  `OCTO_NOTIFY_NAME`, `OCTO_NOTIFY_STATE`, `OCTO_NOTIFY_TITLE`, `OCTO_NOTIFY_BODY`.
  No TOML file yet (still planned separately).
- Built-in notifier: `notify-send octo "<name> is waiting"` on Linux, `osascript` on macOS
  with the text passed as argv (`on run argv`), so nothing needs quoting. A missing
  binary logs one warning and is not retried.
- Notifier processes run via `tokio::process` with null stdio, `kill_on_drop` and a 5 s
  timeout, in a spawned task. The watcher never blocks.
- The attached count is an `Arc<AtomicUsize>` with an RAII guard in the `Attach` branch
  of `connection::serve`, so it can't leak on error paths.
- No wire change → `PROTOCOL_VERSION` stays 3.

## Assumptions
- The autostarted daemon inherits the env of the first `octo` that starts it
  (`start_daemon`, main.rs:143). Changing `OCTO_NOTIFY_CMD` needs `kill-server`. ⚠ Document this.
- When a client detaches while a pane is already waiting, nothing is sent (edge-only, like the TUI).
- On `Lagged`, the watcher resyncs its last-known states from `engine.panes()` without
  notifying (it may miss an edge; acceptable).

## Touches
- `Cargo.toml` (tokio `process` feature), `crates/octo-server/src/notify.rs` (new),
  `crates/octo-server/src/lib.rs`, `crates/octo-server/src/connection.rs`,
  `crates/octo-server/tests/attach.rs`, `crates/octo/src/main.rs`, `docs/agents.md`,
  `docs/architecture.md`, `docs/decisions/0007-daemon-notifications.md` (new)

## Risks
- `notify-send` with no D-Bus session (daemon started over SSH or from a TTY) fails;
  the failure is logged only, so it is silent to the user.
- Integration test timing: hook → tick → PaneUpdated → watcher → `sh` writes a file;
  poll for the file with a deadline, don't sleep a fixed time.
