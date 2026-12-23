# ADR 0090: Stay awake while agents work

Status: Accepted
Date: 2026-12-22

Relates to [ADR 0051](0051-phone-view.md) (phone view) and
[ADR 0053](0053-tailscale-phone-view.md) (reaching it from away).

## Context

A sleeping computer stops its agents and can't serve the phone view. Desktops suspend
after a while without input, which is just when someone has left agents to work.

## Decision

- **On by default.** `[awake] enabled = true`, `grace_min = 30`. With `grace_min = 0`
  a waiting agent doesn't hold the lock.
- **Automatic sleep only.** Choosing Sleep by hand still works and the screen can still
  turn off, so `systemd-inhibit --what=sleep`, which blocks both kinds, is never used.
- **What holds it.** Any pane that is `Working`, or `Waiting` for less than the grace.
  `Starting`, `Idle` and `Exited` don't. `shell` panes never do: a dev server's output
  counts as working and would keep the computer awake forever.
- **Polling.** The daemon reads `engine.panes()` every 5 s. There is no state to resync
  from events, and the grace needs a timer anyway.
- **A helper process holds the lock**, as `notify-send` does for notifications, so there
  is no D-Bus dependency. The helper wraps a shell loop that ends when the daemon's pid
  is gone, which releases the lock even if the daemon is killed.
- **Which helper.** macOS: `caffeinate -i`. A desktop containing `KDE`:
  `kde-inhibit --power`. `GNOME`: `gnome-session-inhibit --inhibit suspend`. Otherwise,
  or if that program is not installed, `systemd-inhibit --what=idle --mode=block`.
- **Release** sends SIGTERM to the helper's process group; ending only the helper would
  leave the shell loop running. On shutdown the daemon waits for the task to end, so
  the lock is released first.
- **Failures.** A helper that exits or can't be started is retried after 60 s, and only
  the first failure is logged. If none is installed, the daemon warns and stops trying.
- No protocol change and nothing in the UI.

## Testing

Unit tests cover the hold rule, the choice of helper and that releasing the lock leaves
no process in its group. On 2026-12-22 formatting, clippy and the tests passed, and the
manual checks on KDE (6.8, systemd 262) were reported as passing: no suspend while an
agent worked, suspend after a one-minute grace, manual Sleep working meanwhile, and the
screen still turning off.

## Not tested

The GNOME and macOS helpers.

## Consequences

- Laptops stay awake on battery too.
- An agent stuck as `Working` keeps the computer awake until it is closed.
- A daemon started over SSH or before login may lack `XDG_CURRENT_DESKTOP` or the
  session bus. It then uses `systemd-inhibit`, which KDE may not treat as holding off
  sleep.
- A desktop helper that is installed but keeps failing is retried; `systemd-inhibit` is
  only the fallback for a missing program.
- A helper that dies by itself is not signalled as a group, so its shell loop may stay
  until the daemon exits.
- KDE lists the lock as "Running Script", not "octo".
