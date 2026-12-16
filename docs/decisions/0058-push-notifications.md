# ADR 0058: Push notifications to a phone

Status: Accepted (amended by [ADR 0060](0060-push-actions.md): opt-in answer buttons,
which also send menu option text)
Date: 2026-12-16
Extends: [ADR 0007](0007-daemon-notifications.md) (notifications while detached),
[ADR 0051](0051-phone-view.md) (phone view)

## Context

ADR 0007's notifications run a command on the computer, and only while no client is
attached. Neither helps someone who walked away from the desk: the notification stays
on the computer, and the TUI is often still attached.

## Decision

**Sink.** The daemon sends a plain `POST` to an ntfy topic URL, with `Title`,
`Tags: octopus` and, when a token is configured, `Authorization: Bearer`. It uses
`ureq` in `spawn_blocking` with a 5 s timeout. A failure or a non-2xx answer is logged
and not retried.

**Content.** The agent's name and that it is waiting (`<name> is waiting` /
`waiting for you`). Activity and screen text are never sent.

**Trigger.** Only the change into a state that needs attention. The daemon sleeps for
`delay_s` (default 30) and posts only if the pane is still waiting with the same
`state_since`. Attached clients are ignored; the delay replaces ADR 0007's
"only while detached". At most one push is sent per pane every 10 s: a wait that comes
due sooner is held until the cooldown ends and checked again. After the
event stream lags, current states are taken as known and nothing is scheduled for them.

**Link.** While the phone view is served, the push has a `Click` header with the page's
URL plus `#pane=<id>`. The URL is read when the push is sent, not when it is scheduled.
The page checks the hash once, after its first successful render: if that agent has a
row, it opens it, scrolls to it and clears the hash.

**Config.** `[push]` in the config file: `url` (`http://` or `https://`; enables the
feature), `token` and `delay_s`. A token without a URL is an error. There is no
environment variable and no protocol change.

## Consequences

- **The topic URL is a secret.** On ntfy.sh anyone who guesses the topic can read the
  pushes. The README says to use a long random topic or to self-host.
- The agent's name, and the phone view's Tailscale or LAN address, pass through the
  ntfy server.
- Two prompts that share one `state_since` (ADR 0052) get a single push.
- A pane already waiting when the watcher resyncs gets no push for that wait.
- The link needs the phone view on when the push is sent, and a browser that holds
  the paired cookie.

## Deviations from the plan

The plan's cooldown was "the same as `notify::COOLDOWN`", which counts from when a wait
is seen. Here it counts from a sent push; otherwise a brief wait that was never pushed
would silence the one after it. Beyond what the plan spelled out: control characters are stripped
from the name, since the title is an HTTP header, and an invalid `url` is left out of
the config error message, since it may hold the topic.

## Verification

Unit tests cover the message, the sender against a local listener (including a 500),
the scheduler's decisions and config parsing. An integration test runs the daemon with
`delay = 0` and checks that one POST arrives for one wait. The deep link is covered
only by a test that the page contains the handling. **It was not tried against ntfy or
on a real phone.**
