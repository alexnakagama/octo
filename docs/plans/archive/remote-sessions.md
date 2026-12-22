Status: done 2026-12-22
Task 9 closed at the user's request: tried over a localhost sshd only. A real network drop and agents surviving the last logout are unverified (ADR 0089).

# Remote sessions
**Goal:** `octo --host devbox` opens the UI on another machine's daemon over SSH and reconnects after a drop; every client command also takes `--host`.   **ADR:** builds on 0001, 0002 (snapshots), 0004; new 0089 at the end

## Decisions
- One host per window; reconnect automatically; a missing or mismatched octo is an error with the fix, never an install — user choices.
- UI transport: spawn `ssh`, which runs a hidden `octo proxy` that copies bytes between stdio and the daemon's socket. No network listener and no `PROTOCOL_VERSION` bump. (`ssh -L` rejected: needs the remote socket path and can't start the daemon.)
- The proxy's first stdout line is a preamble; the client skips anything before it, so shell banners do no harm. It carries the remote octo version and `$HOME`.
- Other commands are forwarded whole (`ssh host octo <args>`), not run over the proxy: exit codes pass through, `kill-server` works across a protocol mismatch, and no command function changes.
- Remote command runs through `$SHELL -lc` with `~/.local/bin` and `~/.cargo/bin` appended to `PATH`: plain ssh commands skip the login profile, and a daemon started that way would not find `claude`.
- Reconnect never passes `--start`, so a daemon stopped on purpose stays stopped and the UI exits as it does today.
- Resync in place through `ServerMsg::Panes`; the daemon already sends every snapshot on attach. Splits and unsent review comments survive.
- While offline, only prefix + `d` works. Other keys are ignored, not queued: replaying old keys into an agent is dangerous.
- First connect may prompt for a password; reconnects use `BatchMode=yes`, as a prompt would draw over the UI.
- Prefix, theme and icons come from the local config; profiles, `[web]` and `[push]` from the remote one.

## Assumptions
- ⚠ Automatic reconnect needs key or agent login. With a password it keeps retrying and shows ssh's last error.
- New agents default to the remote `$HOME` when no pane or workspace folder applies. `octo new` gets `--cwd` to choose.
- Ports, users and jump hosts come from `~/.ssh/config`; there is no `--ssh-args`. No `OCTO_HOST` variable, so agents in panes can't pick it up by accident.

## Touches
- `crates/octo-client/src/remote.rs` (new), `lib.rs`; `crates/octo/src/proxy.rs` (new), `main.rs`; `crates/octo/tests/remote.rs` (new)
- `crates/octo-tui/src/lib.rs`, `app.rs`, `status.rs`; `Cargo.toml`; `README.md`, `docs/architecture.md`, `docs/decisions/0089-remote-sessions.md` (new)

## Risks
- ⚠ systemd can remove `/run/user/<uid>` (the socket) and kill the daemon when the last SSH login ends. Test on a real host; likely fix is documenting `loginctl enable-linger`.
- After a drop, the remote may count the dead client as attached until sshd notices: no away digest or detached notifications meanwhile. Document sshd's `ClientAliveInterval`.
- `writer.send` is awaited in the UI loop, so a stalled link can freeze it until ssh's keepalive gives up (~15 s).
- Ctrl-C on a forwarded `octo wait` leaves the remote `wait` running until it finishes.
- sshd is not running on this machine, so tests use a fake `ssh`; the last task needs a real host.
