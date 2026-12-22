# ADR 0089: Remote sessions over SSH

Status: Accepted
Date: 2026-12-22

Builds on [ADR 0001](0001-process-architecture.md) (client/server),
[ADR 0002](0002-screen-sync.md) (snapshots) and
[ADR 0004](0004-workspace-and-protocol.md) (crates and protocol).

## Context

Agents often run on another machine. Running the UI there inside `ssh` works, but a
dropped link ends it, and its splits and unsent review comments with it.

## Decision

- **`--host <host>`.** The UI stays local and uses the other machine's daemon. One
  host per window. Ports, users and jump hosts come from `~/.ssh/config`. There is no
  `OCTO_HOST` variable, so agents in panes can't pick a host up by accident.
- **Transport.** `ssh` runs a hidden `octo proxy [--start]`, which copies bytes
  between stdio and the daemon's socket. There is no network listener and no
  `PROTOCOL_VERSION` bump. `ssh -L` was rejected: it needs the remote socket path and
  can't start the daemon.
- **Preamble.** The proxy first prints `octo-proxy/1 ok <version> <home>`,
  `octo-proxy/1 not-running` or `octo-proxy/1 error <message>`. The client skips up
  to 64 KiB before it, so shell banners do no harm.
- **Remote command.** It runs through `$SHELL -lc` with `~/.local/bin` and
  `~/.cargo/bin` appended to `PATH`, since a plain SSH command skips the login
  profile and a daemon started that way might not find the agents.
- **Other commands** are forwarded whole (`ssh host octo <args>`): exit codes pass
  through and `kill-server` works across a protocol mismatch. `server`, `hook`,
  `statusline` and `proxy` refuse `--host`.
- **Reconnecting.** A lost link is retried after 1, 2, 4 and 8 s, then every 10 s,
  each try capped at 15 s. Retries use `BatchMode=yes` and never start a daemon, so
  one stopped on purpose stays stopped and the UI exits. A rejected handshake or a
  missing or too old remote octo also ends the UI, with the fix.
- **Resync in place.** The daemon sends every snapshot on attach, so the UI keeps
  splits, focus, unsent review comments and viewed marks. Requests that were waiting
  for an answer are forgotten.
- **Offline.** Only prefix + `d` works. Other input is dropped, not queued, because
  replaying old keys into an agent is dangerous.
- **Config.** Prefix, theme and icons come from the local file; profiles, `[web]` and
  `[push]` from the remote one.
- **No installing.** A missing or mismatched octo is an error that says what to run.

## Testing

The automated tests use a fake `ssh` script that runs the remote command locally. On
2026-12-22 a build was also tried by hand against a temporary `sshd` on the same Linux
machine, listening on `127.0.0.1` only, with key login and zsh as the login shell:

- A daemon started over SSH found `claude` in `~/.local/bin`, which was not on the
  `PATH` that SSH provided.
- With the `sshd` processes stopped for over 30 s, the UI showed it was reconnecting
  within 20 s. Keys typed meanwhile never reached the agents. It came back about a
  second after they resumed, with its split intact.
- With the SSH session killed, it reconnected within 4 s.
- After detaching, with no SSH session left, the agents were still there and the UI
  could reattach.
- A forwarded `kill-server` ended the attached UI, which did not start a new daemon.

## Not tested

No second machine was available, so these have not been checked:

- A real network drop between two machines. Stopping `sshd` only approximates it.
- Whether agents survive the last logout. The test server ran without PAM, so there
  was no login session to end. systemd can remove `/run/user/<uid>`, which holds the
  socket, and kill the user's processes then. `loginctl enable-linger` is the
  expected fix.
- macOS, and `fish` or `csh` as the remote login shell.
- An agent that is only on the `PATH` set in `.zshrc` or `.bashrc`. A non-interactive
  login shell may not read those, so it would probably not be found.

## Consequences

- Automatic reconnect needs key or agent login. With a password it keeps retrying and
  shows ssh's last error.
- After a drop the remote daemon may count the dead client as attached until `sshd`
  notices, so there is no away digest or detached notification meanwhile. `sshd`'s
  `ClientAliveInterval` shortens this.
- The UI awaits its sends, so a stalled link can freeze it until ssh's keepalive
  gives up, about 15 s.
- A forwarded command gets no stdin, and Ctrl-C on `octo wait` can leave the remote
  `wait` running until it finishes.
- The status line compares the daemon's version with the local client's. If the two
  machines have different releases that speak the same protocol, its "to upgrade"
  notice stays after `kill-server`.
