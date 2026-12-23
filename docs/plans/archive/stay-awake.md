Status: done 2026-12-22
# Stay awake while agents work
**Goal:** The daemon blocks automatic sleep while an agent works, and for 30 minutes after it starts waiting, so the phone view stays reachable.   **ADR:** new `docs/decisions/0090-stay-awake.md` (last task); relates to 0051, 0053

## Decisions
- **On by default** (user's choice). Config: `[awake] enabled = true`, `grace_min = 30`; `grace_min = 0` means no grace.
- **Automatic sleep only.** Choosing Sleep by hand still works, and the screen can still turn off. So never use `systemd-inhibit --what=sleep`, which also blocks manual sleep.
- **Hold rule, stateless:** any pane `Working`, or `Waiting` with `state_since` less than `grace_min` ago. `Starting`, `Idle` and `Exited` don't hold.
- **`shell` panes never hold** — a dev server's output counts as working and would keep the PC awake forever.
- **Poll `engine.panes()` every 5 s** instead of following events: no state to resync, and the grace needs a timer anyway.
- **A helper process holds the lock**, like `notify-send` in `notify.rs`; no D-Bus dependency. It wraps `sh -c 'while kill -0 "$0" 2>/dev/null; do sleep 5; done' <daemon pid>`, so the lock also goes away if the daemon is killed.
- **Helper by platform:** macOS `caffeinate -i`; `XDG_CURRENT_DESKTOP` containing `KDE` → `kde-inhibit --power`; containing `GNOME` → `gnome-session-inhibit --inhibit suspend --reason <why>`; otherwise, or if that program is missing, `systemd-inhibit --what=idle --mode=block --who=octo --why=<why>`.
- **Release = SIGTERM to the helper's process group** (`process_group(0)` + `nix` `killpg`), then reap. Killing only the helper leaves the `sh` loop running.
- No protocol change and no UI indicator.

## Checked on this PC (KDE 6.8, systemd 262)
- `kde-inhibit --power` and `systemd-inhibit --what=idle` register with PowerDevil, and both go away on group SIGTERM and on parent death.
- `kde-inhibit` doesn't pass stdin on, so a `cat` that ends at EOF does not work.

## Assumptions
- ⚠ The lock was seen registering, but no real suspend timeout was waited out. Task 5 does that.
- ⚠ GNOME and macOS helpers are untested.
- KDE shows the lock as "Running Script", not "octo".

## Touches
- `crates/octo-server/src/awake.rs` (new), `crates/octo-server/src/lib.rs`, `crates/octo-server/tests/attach.rs`
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `README.md`, `docs/architecture.md`

## Risks
- An agent stuck in `Working` keeps the PC awake until it is closed.
- Laptops on battery stay awake too; the README must say how to turn it off.
- A daemon started before login or over SSH may lack `XDG_CURRENT_DESKTOP` or the session bus, so it falls back to `systemd-inhibit`, which KDE may treat as a screen lock only.
