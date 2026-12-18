# ADR 0078: While you were away

Status: Accepted
Date: 2026-12-18

Builds on [ADR 0007](0007-daemon-notifications.md) (the daemon watches panes while
detached) and [ADR 0077](0077-file-activity-view.md) (touched files).

## Context

After reattaching, the sidebar shows where each agent is now, not what it did in
the meantime: how many turns it finished, what it changed, or whether its pull
request broke. The TUI isn't running while detached, so it can't tell.

## Decision

The daemon keeps an away log and hands a digest to the client that reattaches. The
TUI shows it as a dismissible list, and Enter jumps to an agent.

- **The log is in `octo-server`**, which already counts attached clients, so
  `octo-core` stays free of socket concepts. It starts when the last client
  detaches and is taken when the next one attaches. The count changes and the log
  starts or is taken under one lock. A second concurrent client gets nothing.
- **The digest travels in `ServerMsg::Welcome`** (`away: Option<AwayDigest>`), so
  it arrives with the pane list. `PROTOCOL_VERSION` 29 → 30.
- **Only finished turns are observed** (Working → Waiting or Idle). The rest is
  read off the panes when the log is taken: files touched and exits since the
  detach, a new wait, and the pull request status compared with the one saved then.
  Each pane sends at most 8 file names, plus the total.
- **The daemon records events only.** The TUI adds what it already has in
  `PaneInfo`: wait time and text, exit code and pull request number.
- **The threshold is the TUI's**: `away_digest_min` in the config (default 5, `0`
  never opens it at startup). The daemon sends a digest whenever something
  happened, so "While you were away" in the command palette can open it at any
  time during that run of the TUI, whatever the threshold.
- Rows: waiting agents first, then exited, then the rest. `j`/`k`, the arrows or
  the wheel move, `Enter` jumps, `Esc` or `q` closes.

Rejected: building the digest in the client from a saved copy of `PaneInfo`. It
can't count turns that happened while the client was gone.

## Consequences

- The digest is lost if the daemon restarts while you are detached.
- A digest is handed out once. Detaching again starts a new log.
- Panes removed while you were away are left out.
- "Waiting" and "exited" are shown only while they still hold, so a reopened list
  can lose lines or rows. When none are left it says "Nothing new".
- The daemon keeps 50 touched files per pane, so a full list shows as "50+ files".
  Files changed without a hook report (see ADR 0077) aren't listed.
- A pull request whose status wasn't known at the detach counts as a change.
- The log follows engine events on its own task, so a turn that ends right around
  an attach or detach may be miscounted.
- The notifier task now runs even with `notify_cmd = "off"`, to feed the log.
- TUI only: no CLI or phone view. `AwayDigest` is plain protocol data, so the
  phone view can use it later.

## Deviations from the plan

- A row with nothing left to say is dropped, not only rows of removed panes.
- The status line has an `AWAY` badge and key hints.
- The mouse wheel moves the selection. Unlike the file view, a click outside
  doesn't close the list.
