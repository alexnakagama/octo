Status: done 2026-12-18
# Start agents from GitHub issues
**Goal:** Pick open GitHub issues (TUI picker or `octo new --issue N`) and start one agent per issue in its own worktree, prompted with the issue; the PR octo opens for it says `Closes #N`.   **ADR:** none yet (builds on 0027 open-pr, 0028 pr-tracking, 0034 new-agent dialog)

## Decisions
- Read-only toward GitHub: `gh issue list` / `gh issue view`, never comment or assign — user choice.
- The daemon fetches the issue and builds the prompt at spawn time (`SpawnRequest.issue: Option<u64>`), so the TUI and CLI share one path and the TUI never runs `gh`.
- Prompt = title + body + last 5 comments + issue URL + optional user note — user choice.
- `ListIssues` and an issue spawn go through the server's `off_connection` thread (`waits_on_network`), like `OpenPr`; gh must not stall a connection.
- Picker: Space toggles, Enter opens the existing spawn form with the issues attached (prompt field becomes "note", worktree forced on); submit sends one `Spawn` per issue. Reuses profile choice instead of a new form.
- Issue number lives on `PaneInfo.issue` (sidebar/card show `#142`) and `SavedPane.issue` (`#[serde(default)]`), so `Closes #N` survives a daemon restart.
- `run_gh` is generalised to take a directory instead of a `&Worktree` so issue calls work from any cwd in the repo.
- Prefix key `I` (free) and a palette entry, via `commands.rs` GROUPS; help screen updates itself (ADR 0045).

## Assumptions
- ⚠ Branch/pane name is `issue-<N>-<title-slug>` (slug ≤ 40 chars), not `octo/<N>-…`: `slugify` (worktree.rs:660) drops `/`, and adding a branch parameter isn't worth it.
- `gh issue list --state open --limit 100 --json number,title,labels,assignees,updatedAt` is enough; filtering is client-side with `palette::score`.
- Issue spawns always use a worktree (CLI `--issue` implies `--worktree`).
- Issue images: links stay in the body as-is, nothing is downloaded.
- GitHub only, like PRs; no forge abstraction yet.

## Touches
- `crates/octo-protocol/src/messages.rs`, `lib.rs` (modify; PROTOCOL_VERSION 30 → 31)
- `crates/octo-core/src/issue.rs` (new), `pr.rs`, `engine.rs`, `manifest.rs`, `lib.rs` (modify)
- `crates/octo-server/src/connection.rs` (modify)
- `crates/octo/src/main.rs` (modify)
- `crates/octo-tui/src/issues.rs` (new), `app.rs`, `commands.rs`, `spawn.rs`, `lib.rs` (modify)
- `README.md`, `docs/decisions/0079-start-from-issues.md` (new)

## Risks
- `Engine::spawn` (engine.rs:458) would call gh (~1 s) before taking any lock; it must fetch before `workspaces` is locked, or the fetch blocks every other spawn.
- Long issue bodies: the prompt goes to the agent via the initial-prompt path (ADR 0010); check it doesn't break on very long or multi-line text, and cap the body (e.g. 20 000 chars).
- Manifest `VERSION = 2` (manifest.rs:12): a new defaulted field should not need a bump; confirm older manifests still load.
