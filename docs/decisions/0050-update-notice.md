# ADR 0050: Update notice

Status: Accepted
Date: 2026-12-14
Extends: [ADR 0041](0041-powerline-status-line.md) (status line),
[ADR 0009](0009-config-file.md) (config file)

## Context

The daemon outlives upgrades, so after installing a new octo the old daemon could keep
running; only the help footer showed the two versions. Nothing told the user that a newer
release existed.

## Decision

The status line's right side shows one notice:

1. `daemon <version> · kill-server to upgrade` (warning color) when the daemon's version
   differs from the client's.
2. Otherwise `⬆ <version>` (accent color) when a release newer than the client is known.

The notice is the first thing dropped when there is no room. There is no flash or dialog,
because restarting the daemon ends the agent processes, and no self-update.

**The daemon checks, not the UI.** It is long-lived, so one check serves every client and
attach. It sends `ServerMsg::UpdateAvailable { latest }` after `Welcome` and the
snapshots when a newer release is already known, and to attached clients when that
changes. `PROTOCOL_VERSION` goes from 19 to 20. The UI shows the release only if it is
also newer than the client.

**Network call.** `GET https://api.github.com/repos/alexnakagama/octo/releases/latest`,
unauthenticated, with `User-Agent: octo/<version>` and a 5 second timeout, using `ureq`
with rustls. `/releases/latest` leaves out drafts and prereleases.

**At most once an hour.** The answer is cached in `$XDG_CACHE_HOME/octo/update.json`
(`~/.cache/octo/update.json`), shared by all sessions. The daemon looks at the cache at
start and every 10 minutes, and fetches only when it is an hour old. It was once a day at
first, which hid a new release for too long. A failed fetch records the
attempt too and keeps the previous answer. Errors are only logged at debug level.

**On by default, with an opt-out.** `update_check = false` in `config.toml`, or
`OCTO_NO_UPDATE_CHECK` set to any value. Either one means no task, no network and no
release badge, not even from the cache. The version mismatch warning is local and stays.

**Version comparison** is `octo_protocol::version::is_newer`, since the daemon and the UI
both need it. Only the numeric `major.minor.patch` counts, a leading `v` is ignored, and
an unreadable version is never newer.

## Consequences

- octo now contacts GitHub without being asked. GitHub sees the IP address and the octo
  version.
- `ureq` and rustls add build time and binary size.
- Sessions whose daemons start together can each fetch once, as the cache has no lock.
- Pre-release suffixes are ignored, so a build of `0.4.0-rc1` isn't told about `0.4.0`.
- The mismatch warning appears only when both versions speak the same protocol; otherwise
  the handshake refuses the client first.
- The warning also appears, with the same hint, when the client is older than the daemon.
