# Update notice
**Goal:** Tell the user (1) when the running daemon's version differs from the client's, and (2) when a newer octo release exists on GitHub, via the status line.   **ADR:** none yet (0050 written at the end)

## Decisions
- Version compare lives in `octo-protocol` (`version::is_newer`): server and TUI both need it; tui/client must not depend on core.
- The daemon checks for releases, not the TUI: it's long-lived, so one check serves every client and every attach.
- Fetch with `ureq` (blocking, rustls) in `spawn_blocking`, 5s timeout, `GET https://api.github.com/repos/alexnakagama/octo/releases/latest`, UA `octo/<version>`. `/releases/latest` skips drafts and prereleases, which matches `release.yml`.
- At most one network check per 24h, gated by `$XDG_CACHE_HOME/octo/update.json` (`~/.cache/octo/update.json`), shared by all sessions. A failed fetch still records `checked_at`, so no retry storm.
- New push message `ServerMsg::UpdateAvailable { latest }`, sent right after `Welcome` if already known, and to every attached client when it changes (`tokio::sync::watch`). `Welcome` is unchanged. Bump `PROTOCOL_VERSION` 19 → 20.
- On by default. Opt out with `update_check = false` in config.toml or `OCTO_NO_UPDATE_CHECK` (any value). Opting out → `ServerConfig.update_cache = None` → no task, no network.
- Status line, right side: a stale-daemon warning (`daemon 0.2.1 · kill-server to upgrade`) takes precedence over the release badge (`⬆ 0.4.0`). Only one shows at a time, and it is the first segment dropped when there's no room.
- No self-update; the badge only informs.

## Assumptions
- Tags look like `v0.4.0`; strip a leading `v`. Unparseable versions → never "newer".
- ⚠ Pre-release suffixes (`0.4.0-rc1`) are ignored: compare numeric `major.minor.patch` only.
- ⚠ "kill-server to upgrade" is safe because panes are restored (ADR 0008). Agent processes still die, so the hint must not be pushy (no flash, no dialog).
- Today the mismatch only shows in the help footer (`crates/octo-tui/src/view.rs:2963-2975`); the footer stays as is.

## Touches
- `crates/octo-protocol/src/{version.rs (new), lib.rs, paths.rs, messages.rs}`
- `Cargo.toml`, `crates/octo-server/Cargo.toml`, `crates/octo-server/src/{update.rs (new), lib.rs, connection.rs}`, `crates/octo-server/tests/attach.rs`
- `crates/octo/src/{config.rs, main.rs}`
- `crates/octo-tui/src/{app.rs, status.rs}`
- `README.md`, `docs/decisions/0050-update-notice.md` (new)

## Risks
- `ureq` + rustls adds build time and binary size; check `cargo tree -p ureq` and that it builds on MSRV 1.88.
- GitHub rate limit (60/h unauthenticated per IP) is irrelevant at once a day, but 403/429 must take the failure path, not crash.
- The daemon must not panic: every error in `update.rs` becomes `None` plus a `tracing::debug!`.
