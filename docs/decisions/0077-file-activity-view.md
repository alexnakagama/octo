# ADR 0077: File activity view

Status: Accepted
Date: 2026-12-18

Builds on [ADR 0016](0016-activity-detail.md) (activity) and
[ADR 0039](0039-overlap-warnings.md) (overlaps).

## Context

With several agents running, there was no single place to see which files were
being changed, by whom, or whether two agents were on the same one. The activity
line shows one agent's latest action, and overlap warnings only cover worktrees.

## Decision

An overlay, sized to its rows, lists changed files, one per file and workspace, with
the agents on each and how long ago. Enter jumps to the newest of them.

It merges two sources in the TUI:

- **Touches**, from hooks. `octo hook` sends the path of an `Edit`, `Write`,
  `MultiEdit` or `NotebookEdit` PreToolUse call as `ClientMsg::Hook.file`, rather
  than the UI parsing it back out of the activity text. `Read` is not a touch.
- **Changed files**, from git, already measured per worktree for overlaps.

Details:

- Protocol: `PaneInfo.touched: Vec<FileTouch>` (newest first, one per path, at
  most 50) and `PaneInfo.changed_files` (sorted, at most 200).
  `PROTOCOL_VERSION` 28 → 29.
- The engine makes a path relative to the pane's worktree, else to its `cwd`, else
  keeps it absolute, so that hook paths match git's.
- A file is marked `⚠` when two or more agents are on its row.
- Within a workspace, the newest touch comes first, then the files only git
  reports, by path. Touches older than 30 minutes are dropped unless git still
  reports the file.
- Opened with prefix `F` or the palette entry "Files". `Esc`, `q`, `F` or a click
  outside closes it.
- TUI only: no CLI or phone view.

## Consequences

- Touches are kept in memory: a daemon restart or a pane restart loses them.
- A touch is recorded before the tool runs, so a refused or failed edit still
  shows.
- Codex edits through `apply_patch`, which is not parsed, so its files show only
  from git, and only with a worktree. Panes without a worktree show only touches.
- Rows are matched by relative path within a workspace, not by file on disk. An
  agent in a worktree and one in the main checkout are marked as sharing a file,
  as intended. Two agents without worktrees in different directories that each
  edit, say, `src/main.rs` are marked too, though the files differ.
- `PaneUpdated` is now sent on every edit, with both lists.

## Deviations from the plan

- Rows are grouped by workspace, in the bar's order, with a heading per workspace
  when there are several. The newest-first order applies within each.
- The selection follows its file when rows reorder.
- The status line has a `FILES` badge and key hints.
- A click outside the view closes it, as in the help screen.
- Only the directory of a reported path is resolved through symlinks, since a new
  file may not exist yet.
