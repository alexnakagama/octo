Status: done 2026-12-12
# Workspace folder
**Goal:** `cd` to a project in a workspace's shell and new agents start there, not where octo was launched. The form shows the folder, and unnamed workspaces take the project's name.   **ADR:** amends [0015](../../decisions/0015-workspaces.md) and [0034](../../decisions/0034-new-agent-dialog.md); new 0038 in the last task

## Decisions
- `PaneInfo.cwd` becomes the live folder for shells — the form, the pane title and session restore all read it already, so there is no new field and no `PROTOCOL_VERSION` bump.
- Read `/proc/<pid>/cwd` in the 250 ms `tick` — needs no shell setup (unlike OSC 7), and the 2 s pass would miss `cd x`, `Ctrl-B c`.
- Only panes with profile `shell` and no custom command are followed. Agents keep the folder they started in.
- Default folder, first match: the focused pane's, the workspace's, the one octo was launched from. The client decides and always sends it, so what the form shows is what runs.
- A focused pane with its own worktree gives the main repository, so worktrees don't nest.
- A missing folder is an error. Today `portable-pty` silently falls back to `$HOME`.
- A workspace isn't pinned to the first folder visited: one wrong `cd` would stick.
- octo names a workspace only while `auto_named` holds: created without a name and never renamed. A shell's `cd` into another project renames it; a new pane names it only if it still has its number.
- Project = nearest ancestor with a `.git` directory, else with a `.git` file. That gives the main repo for octo's worktrees, and no git process runs.

## Assumptions
- ⚠ `main` is never renamed: scripts may target it.
- ⚠ Outside a repository the name stays as it is, so `cd ~/Downloads` renames nothing.
- Workspaces saved by an older octo count as named by the user.
- macOS has no `/proc`, so it keeps the start folder; the form's folder field still works there.
- A shell started inside the shell (`nix develop`, `ssh`) isn't followed.

## Touches
- `crates/octo-protocol/src/{paths,messages}.rs`, `crates/octo-core/src/{worktree,pane,engine,manifest,lib}.rs` (modify), `crates/octo-core/src/folder.rs` (new)
- `crates/octo-tui/src/{spawn,app,view}.rs` (modify)

## Risks
- `tick` runs on the async runtime. Reading the link is cheap, but `is_dir` and the `.git` search can hang on a dead network mount, so they run only when the link changed.
- A deleted folder reads as `/path (deleted)`: keep the last good value.
- Two shells in different projects make the name follow whichever moved last, until the workspace is renamed.
