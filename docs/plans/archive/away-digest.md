Status: done 2026-12-18

# While you were away

**Goal:** When the first client reattaches after at least 5 minutes with no client attached, show a dismissible list of what each agent did in that time: turns finished, now waiting, exited, files touched and PR status changes. Enter jumps to an agent.   **ADR:** to write, 0078

## Decisions
- The daemon keeps the away log, because the TUI isn't running while detached. It lives in `octo-server`, which already tracks attaching (`AttachGuard`), so `octo-core` stays free of socket concepts.
- The log starts when the attached count drops to 0 and is taken when it goes 0→1. Only that first client gets the digest. A second concurrent client gets `None`.
- The digest goes in a new `away: Option<AwayDigest>` field of `ServerMsg::Welcome`, not a separate message, so it arrives together with the pane list. This bumps `PROTOCOL_VERSION` from 29 to 30.
- The digest records events only. The TUI combines it with the live `PaneInfo` for current state, wait text and exit code, so nothing is sent twice.
- Only "turns finished" needs observing while detached: it counts Working→Waiting/Idle transitions. Files, exits and PR status are computed by diffing at attach time: `touched[].at >= since`, `state_since >= since`, and PR status before vs. after.
- The threshold is applied in the TUI (`away_digest_min = 5` in config, `0` = off). The daemon always sends the digest when there are changes, so the TUI can also reopen it from the command palette.
- UI: a new `Mode::Away { selected }` overlay modelled on `Mode::Files` (j/k to move, Enter jumps, Esc closes).
- Rejected: building the digest on the client from a saved copy of `PaneInfo`. It can't count turns that happened while the client was gone.

## Assumptions
- The digest is lost if the daemon restarts while you're detached. That's acceptable.
- ⚠ `touched` is capped at 50 entries (`touch.rs:8`), so a busy agent's file list may be cut short. Show the count as "50+".
- Panes removed while you were away are left out of the digest.
- The phone view is out of scope. `AwayDigest` is plain protocol data, so the phone can use it later.

## Touches
- `crates/octo-protocol/src/{lib.rs,messages.rs}` (modify)
- `crates/octo-server/src/away.rs` (new), `connection.rs`, `lib.rs` (modify)
- `crates/octo-client/src/lib.rs` (modify)
- `crates/octo-tui/src/{away.rs (new),app.rs,view.rs,commands.rs,lib.rs}` (modify)
- `crates/octo/src/{config.rs,main.rs}` (modify), README

## Risks
- Race between counting attaches and taking the log. Change the count and start or take the log under one `sync::lock`. The notifier reads the atomic without the lock and doesn't need to change.
- The observer task must see `PaneUpdated` events while detached. Reuse the subscription loop in `notify_while_detached` rather than adding a second subscriber that can lag behind.
