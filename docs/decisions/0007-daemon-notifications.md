# ADR 0007: Notifications while detached

Status: Accepted. Extended by [ADR 0058](0058-push-notifications.md)
(push notifications to a phone)
Date: 2026-12-11

## Context

Notifications came only from the attached TUI. Agents keep running after you detach,
so one that got blocked waiting for you went unnoticed until you attached again.

## Options considered

### A. A separate notifier process attached to the daemon
Keeps the daemon unchanged, but it's one more process to start and keep alive, and
it needs the protocol to tell it apart from a UI.

### B. The daemon always notifies, and the TUI stops
One place for the logic, but the daemon doesn't know which pane is focused (that
would take a new protocol message), and it can't ring the bell of your terminal.

### C. The daemon notifies only while no client is attached (chosen)
The TUI keeps handling the attached case, so there are no duplicates and no wire
change.

## Decision

**Option C.** The logic is in `octo-server/src/notify.rs`, driven by
`EngineEvent::PaneUpdated`. `octo-core` doesn't know about clients.

- The daemon counts `Attach` connections. Control clients (`octo ls`, `octo hook`)
  don't count.
- Only a change to waiting notifies, at most once every 10 s per pane, as in the TUI.
- `OCTO_NOTIFY_CMD` configures it: unset or blank uses the desktop notifier
  (`notify-send`, or `osascript` on macOS), `off`/`0`/`false` disables it, and
  anything else runs with `sh -c`, with the pane described in `OCTO_NOTIFY_*`
  variables (see [Notifications](../agents.md#while-detached)).
- Pane details reach the command only through its environment, and the text reaches
  `osascript` as arguments, so a pane name is never interpreted as code.
- Notifier processes run in their own tasks, with no stdio and a 5 s timeout, so
  they never hold up the daemon.
- No protocol change.

## Consequences

- Gains: a blocked agent is noticed with no UI open.
- Detaching while a pane is already waiting sends nothing.
- One attached client silences the daemon, even if nobody is looking at it.
- Failures are only logged. Without a D-Bus session (daemon started over SSH or from
  a TTY), desktop notifications fail without any visible sign.
- The setting comes from the environment of whoever started the daemon, and changing
  it means restarting the daemon, which ends its panes.
- If the daemon falls behind on events, it takes the current states as known and may
  miss a notification.
- Revisit if: the planned config file arrives (move the setting there), or users need
  to be notified while a client is attached somewhere else.
