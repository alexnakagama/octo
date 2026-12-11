# ADR 0012: Scripting commands (`wait`, `capture`, `diff`, `ls --json`)

Status: Accepted
Date: 2026-12-11

## Context

`octo new` and `octo send` let a script start an agent and give it work, but not
read its result or know when it is done. Scripts and other agents need to block
until a pane finishes and to read what it printed.

## Options considered

### A. Poll `ListPanes` from the client
Misses short-lived states and adds up to 250 ms of delay. Rejected.

### B. Server-side wait (chosen)
The server subscribes to engine events, so it sees every change.

## Decision

- `ClientMsg::Wait { pane, until, change }` on a Control connection; the reply is
  `ServerMsg::Waited(PaneInfo)`. The server subscribes to engine events *before*
  it reads the pane's state, so no change slips between the two. On `Lagged` it
  re-reads the pane list.
- `--change`: the pane must first leave the state it was in when the wait began,
  then reach a target. Without it, the wait returns at once if the pane is
  already in a target state. Use `--change` after `send` to avoid the race.
- `--timeout` (`N`, `Ns`, `Nm`, `Nh`) is applied on the client; the protocol
  carries no timeout.
- `ClientMsg::Capture { pane, scrollback }` → `ServerMsg::Captured`: plain text
  from the server's vt100 screen (`Engine::capture`, under the pane lock), with
  trailing blank rows trimmed. `--scrollback` puts up to 2000 rows of history
  first; on the alternate screen only the screen is returned
  ([ADR 0002](0002-screen-sync.md)). `--lines N` keeps the last N lines.
- `octo diff` reuses `ClientMsg::Diff`. `octo ls --json` prints `Welcome.panes`
  as serde writes it (e.g. `"Waiting"`, `{"Exited":{"code":0}}`); with no server
  it prints `[]`.
- Exit codes of `octo wait`: 0 target reached; 1 error or pane closed; 2 timeout;
  3 pane exited and `exited` was not a target. It prints `<name>: <state>`.
- `PROTOCOL_VERSION` 6 → 7.

## Consequences

- **Leaked waiter.** While a wait is pending the Control loop doesn't read the
  socket (frame reads aren't cancel-safe), so the server can't see the client
  leave on timeout or Ctrl-C. The task lives until the state matches, the pane is
  removed or the server shuts down. It is cheap, but it is a leak.
- The heuristic `Waiting` state (quiet after output) can fire while an agent is
  only thinking, so with profiles without hooks `wait` may return early.
- `ls --json` has no schema of its own; changing `PaneInfo` changes the output.
