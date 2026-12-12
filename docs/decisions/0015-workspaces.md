# ADR 0015: Workspaces (named groups of panes in one session)

Status: Accepted, amended by [ADR 0038](0038-workspace-folder.md) (spawn folder, automatic
names)
Date: 2026-12-11

## Context

All panes of a session shared one grid, sidebar and focus. With many agents across
several projects there was no way to group them, and a TUI-only grouping would have
been lost on detach and invisible to scripts.

## Decision

- **The server owns workspaces.** `octo-core` keeps a `WorkspaceId → WorkspaceInfo`
  map next to the panes; `PaneInfo.workspace` says where a pane lives. They are shared
  by every client, saved by session restore and targetable from the CLI.
- There is always at least one workspace: the engine starts with `WorkspaceId(1)`
  named `main`. Closing the last one is an error. Closing another kills its panes
  through `Engine::close` (worktree cleanup unchanged); the TUI asks for `y` first.
- Spawn cwd, first match wins: `req.cwd`, the workspace's cwd, the daemon's cwd.
  `SpawnRequest.workspace: None` means the lowest id, so old scripts keep working.
- Lock order: workspaces before panes. `spawn` holds the workspaces lock across its
  check and `start_pane`, so a concurrent close can't strand a pane.
- Protocol: requests `CreateWorkspace`, `RenameWorkspace`, `CloseWorkspace`; replies
  `WorkspaceCreated`; broadcasts `WorkspaceAdded`, `WorkspaceUpdated`,
  `WorkspaceRemoved`; `Welcome.workspaces`. `PROTOCOL_VERSION` 8 → 9.
- Manifest v2 adds `workspaces: Vec<SavedWorkspace>`; `SavedPane.workspace` is an
  index into it (out of range → lowest id). A v1 file still loads, with all panes in
  one `main`. `save_on_change` also reacts to workspace events.
- TUI: sidebar, tiles, `n`/`p` and `x` targets cover the current workspace; focus and
  zoom are remembered per workspace. `a` and the overview reach every workspace and
  switch to the target's. A one-row bar (`N:name`, `●k` waiting) shows only with 2+
  workspaces; clicking an entry switches. Right-clicking any entry (without switching
  to it), or clicking the current one, opens a small menu below it (Rename,
  prefilled with the name; Close, which asks `y` first), `Mode::Menu`;
  keys `↑/↓`, `Enter`, `r`, `c`, `Esc`, and a click outside closes it. The selection
  follows the pointer. Right-clicking an agent's sidebar entry or title bar opens the
  same menu for that agent, below the pointer and without focusing it.
- Prefix keys (tmux-like): `C` new then name prompt, `1`–`9` jump, `(`/`)` previous/
  next, `,` rename, `&` close. The prompt is `Mode::Prompt`, editing `App::input`.
- CLI: `octo workspace {new [name] [--cwd], ls, rename, close}`,
  `octo new --workspace <ws>`, a workspace column in `octo ls`. `<ws>` is an id or a
  unique name.

## Deviations from the plan

- `octo-client::Welcome` also gained `workspaces` (needed to compile and test).
- `octo new` always sends its own cwd, so a workspace cwd is bypassed from the CLI;
  only the TUI omits it. Not fixed.
- Checked by hand through the CLI only; the new TUI keys are covered by unit tests.

## Consequences

- Gains: grouping that survives detach and restart, scriptable, no change for
  single-workspace users.
- Limits: the TUI can't set a workspace cwd (only `octo workspace new --cwd`); panes
  can't move between workspaces.
