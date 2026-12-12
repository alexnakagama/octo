# ADR 0038: A workspace follows its shell's folder

Status: Accepted
Date: 2026-12-12

Amends [ADR 0015](0015-workspaces.md) (where a new pane starts, and what an unnamed
workspace is called) and [ADR 0034](0034-new-agent-dialog.md) (the form has a folder
field).

## Context

New agents started where octo was launched, or in the workspace's folder. After
starting octo from `~` and `cd`-ing to a project in a shell, `Ctrl-B c` still offered
`~`, and nothing on screen said so. Unnamed workspaces were called by their number.

## Decision

**Shells are followed.** `PaneInfo.cwd` of a running shell is the folder it is in
now; for other panes it is still the folder they started in. The daemon reads
`/proc/<pid>/cwd` on its 250 ms tick. Unlike OSC 7 this needs no shell setup, and the
2 s pass would miss `cd x`, `Ctrl-B c`. Only panes with profile `shell` and no custom
command count. A folder that isn't a directory (deleted) leaves the last good one.
The field already existed, so the form, pane title and session restore use it and
`PROTOCOL_VERSION` is unchanged.

**The form chooses the folder.** It has a `folder` field between name and worktree.
The default, first match: the focused pane's folder, the workspace's, the one octo
was launched from. A focused pane with its own worktree gives the main repository,
so worktrees don't nest. The TUI always sends the folder, so what the form shows is
what runs.

- The default is muted until edited. Blank means the default, `~` is the home
  directory and a relative path is inside the default.
- Ctrl-U empties the folder or the name. Ctrl-N keeps the folder for the next agent.

**A missing folder is an error** ("no such folder: …"), checked before a worktree is
created. `portable-pty` would silently start in the home directory.

**Unnamed workspaces take the project's name**, until the user renames them.

- The project is the nearest ancestor with a `.git` directory, else with a `.git`
  file. That gives the main repository for octo's worktrees, and no git process runs.
  Outside a repository the name stays.
- A shell's `cd` into another project renames. A new pane names the workspace only
  while it still has its number.
- A name already taken gets `-2`, `-3`, …
- Only workspaces created without a name qualify, so `main` is never renamed and
  scripts can keep targeting it.
- The manifest saves this as `SavedWorkspace.auto_named`. Workspaces saved before
  count as named by the user.

A workspace isn't pinned to the first folder visited: one wrong `cd` would stick.

## Deviations from the plan

- After a failed start, a folder that Ctrl-N left in place doesn't count as typed, so
  the failed form still comes back over it.
- The taller form moved the welcome screen's threshold for dropping the logo by a row.

## Consequences

- macOS has no `/proc`: shells keep their start folder there, and only the form's
  folder field and naming at start work.
- A shell run inside the shell (`nix develop`, `ssh`) isn't followed, nor is a
  config profile with a name other than `shell`.
- `/proc` gives the resolved path. A shell started through a symlink shows the target
  after the first tick, which counts as a move and can rename the workspace.
- Two shells in different projects make the name follow whichever moved last, until
  the workspace is renamed.
- A name given by octo can change, so scripts should use the id of such a workspace.
- Restore doesn't check folders, so a session still comes back: a pane whose folder
  is gone starts in the home directory.
- The tick runs on the async runtime. The `.git` search and directory check run only
  when a shell's folder changes, but can still hang on a dead network mount.
