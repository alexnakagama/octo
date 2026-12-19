Status: done 2026-12-18
# Welcome launchpad
**Goal:** The welcome screen says where you are (folder, branch, changed files, open issues), warns only about tools that aren't ready, and the octopus blinks.   **ADR:** to write (0082); amends 0023 and 0035

## Decisions
- One info row under the tagline: `~/code/octo · ⎇ master · 3 changed · 4 issues (Ctrl-B I)`. The folder is known at once and the rest fills in on the same row, so late replies don't move the form.
- One problem row, only when something is wrong — user choice. The first that applies: git missing, chosen profile's command missing, gh missing, gh not logged in.
- A missing agent is reported only while it is the one chosen in the form: someone who only uses Claude must not be told about Codex forever.
- `gh` runs, and is reported on, only if the repository has a `github.com` remote.
- Two requests, `RepoInfo` (local) and `GithubInfo` (network), so a slow `gh` doesn't hold back the branch. Both are answered off the connection: `git status` can be slow too.
- They never answer `ServerMsg::Error`: the client would flash it and may take it for a failed spawn (`app.rs:1408`). Failures are values.
- The count reuses `issue::list` (capped at 100, shown as `100+`) instead of a new `gh` query.
- Issues stay on prefix `I` — user choice. The open form ignores the prefix today (`app.rs:4075`), so it learns this one chord.
- `animations = false` stops the blink and the tentacles; today the logo ignores it.

## Assumptions
- Fetched when the welcome screen appears, its folder changes or the form opens; no polling while it stays up.
- The row describes the default folder, not one being typed in the form.
- ⚠ With text in the task field, prefix `I` flashes "clear the task to pick issues" instead of discarding it.
- GitHub Enterprise remotes count as "no GitHub": no count, no warning.
- Commands are looked up on the daemon's `PATH` (or the profile's own), since that is what panes get.

## Touches
- `crates/octo-protocol/src/{messages,lib,frame}.rs` (modify; PROTOCOL_VERSION 31 → 32)
- `crates/octo-core/src/launch.rs` (new), `engine.rs`, `lib.rs` (modify)
- `crates/octo-server/src/connection.rs`, `tests/attach.rs` (modify)
- `crates/octo-tui/src/{app,spawn,logo,view}.rs` (modify)
- `README.md`, `docs/architecture.md`, `docs/decisions/0082-welcome-launchpad.md` (new)

## Risks
- "Not logged in" is recognised by `gh auth login` in gh's error text; a reworded message falls back to showing nothing.
- 80x24 is tight: the logo must still fit there with the info row (task 8 tests it).
