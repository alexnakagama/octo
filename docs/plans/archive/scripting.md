Status: done 2026-12-11

# Scripting: `wait`, `capture`, `diff`, `ls --json`
**Goal:** Let shell scripts and other agents read panes and block until an agent
finishes, adding to `octo new`/`send`.   **ADR:** new `0012-scripting.md` (final task); builds on 0010.

## Decisions
- `wait` is handled by the server: `ClientMsg::Wait` on a Control connection. The server subscribes to engine events *before* it reads the pane's state, so no change can slip between the two. Rejected: polling `ListPanes` from the client, because it misses short-lived states and adds up to 250 ms of delay.
- `--change`: the pane must first leave the state it was in when the wait started, then reach the target. Without the flag, wait returns at once if the pane is already in the target state. This avoids the race in `send && wait`.
- `--timeout` is applied on the client (`tokio::time::timeout`), so the protocol carries no timeout.
- `capture` gets the plain text from the server's vt100 screen (`Engine::capture`). Parsing escape-coded snapshots in the client is avoided.
- `diff` reuses `ClientMsg::Diff`, and `ls --json` serializes `Welcome.panes`. Neither needs a protocol change.
- New `ClientMsg`/`ServerMsg` variants, so `PROTOCOL_VERSION` goes from 6 to 7.

## Assumptions
- `wait --until` takes a comma-separated list of `working|waiting|idle|exited`, defaulting to `waiting,idle`.
- Exit codes for `wait`: 0 = target state reached; 1 = error, or the pane was closed; 2 = timeout; 3 = the pane exited and `exited` was not a target. It prints the final state.
- ⚠ The `--timeout` format is a plain number of seconds or `Ns`/`Nm`/`Nh`, parsed by hand (no `humantime` dependency).
- `capture` prints the visible screen with trailing blank lines trimmed. `--scrollback` puts the history (up to 2000 rows) before it. `--lines N` keeps only the last N lines.
- On the alternate screen, `--scrollback` gives only the screen, which matches ADR 0002's limit.
- ⚠ `ls --json` prints `PaneInfo` exactly as serde writes it, so state looks like `{"Exited":{"code":0}}` or `"Waiting"`. No separate JSON schema.

## Touches
- `crates/octo-protocol/src/{messages.rs,lib.rs}` (modify)
- `crates/octo-core/src/{term.rs,pane.rs,engine.rs}` (modify)
- `crates/octo-server/src/connection.rs` (modify), `crates/octo-server/src/wait.rs` (new), `crates/octo-server/tests/attach.rs` (tests)
- `crates/octo/src/main.rs` (modify)
- `docs/architecture.md`, `docs/agents.md`, `docs/decisions/0012-scripting.md`

## Risks
- If the client disconnects (timeout, Ctrl-C) while a wait is pending, the server can't tell: the Control loop doesn't read during the wait, and frame reads aren't cancel-safe. The waiting task stays until the state matches, the pane is removed, or the server shuts down. It is cheap, but it is a leak.
- The waiter must handle `broadcast::error::RecvError::Lagged` by re-reading `engine.panes()`, or it can miss the change it is waiting for.
- The heuristic `Waiting` state (quiet after output) can fire while an agent is only thinking, so scripts using non-Claude profiles may return early.
