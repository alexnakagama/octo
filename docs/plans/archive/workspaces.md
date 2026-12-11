Status: done 2026-12-11

# Workspaces
**Goal:** Named groups of panes inside one session (like tmux windows). Each workspace has its own
tiles, focus and zoom, and an optional cwd for new agents. Attention and notifications still
cover every workspace.   **ADR:** `docs/decisions/0015-workspaces.md` (written last)

## Decisions
- The server owns workspaces. `octo-core` keeps a `WorkspaceId → WorkspaceInfo` map next to
  the panes, and `PaneInfo.workspace` says where each pane lives. Workspaces are saved by
  session restore, shared by every attached client, and scripts can target them. Rejected:
  TUI-only grouping, which would be lost on detach and invisible to the CLI.
- There is always at least one workspace. The engine starts with `WorkspaceId(1)`, named
  `main`. Closing the last workspace is an error.
- Closing a workspace kills its panes through `Engine::close` (worktree cleanup works as it
  does now). The TUI asks for `y` first (`Pending::CloseWorkspace`).
- Spawn cwd, first match wins: `req.cwd`, then the workspace's cwd, then the daemon's cwd.
  The TUI sends `cwd: None` when the workspace has a cwd, and its own cwd otherwise.
- `SpawnRequest.workspace: Option<WorkspaceId>`: `None` means the lowest id, so old scripts
  keep working.
- Protocol: `CreateWorkspace`, `RenameWorkspace`, `CloseWorkspace` requests. Broadcast events
  `WorkspaceAdded`, `WorkspaceUpdated` and `WorkspaceRemoved`. `Welcome` gains `workspaces`.
  `PROTOCOL_VERSION` 8 → 9.
- Manifest v2 adds `workspaces: Vec<SavedWorkspace>`, and `SavedPane.workspace` holds an
  index into that list. A v1 manifest still loads: all its panes go into one `main` workspace.
- TUI: the sidebar, tiles, `n`/`p` and the `x` targets only cover the current workspace.
  Focus and zoom are remembered per workspace. `a` (next waiting) and the overview reach every
  workspace, and switch to the target pane's workspace.
- A one-row workspace bar at the top appears only when there are 2 or more workspaces, so a
  single-workspace user sees no change. Each entry shows `N:name`, plus `●k` when that
  workspace has panes waiting on you. Clicking an entry switches to it.
- Prefix keys follow tmux: `C` new (then a name prompt), `1`–`9` jump, `(`/`)` previous/next,
  `,` rename, `&` close. The name prompt is a new `Mode::Prompt` that edits `App::input`
  (`Mode` stays `Copy`).
- CLI: `octo workspace {new [name] [--cwd], ls, rename <ws> <name>, close <ws>}`,
  `octo new --workspace <ws>`, and a workspace column in `octo ls`. `<ws>` is an id or a
  unique name, using the same rule as `find_pane`.

## Assumptions
- ⚠ The TUI can't set a cwd for a new workspace; only `octo workspace new --cwd` can. A cwd
  prompt can come later.
- Moving a pane between workspaces is out of scope.
- `1`–`9` are free in `on_key_prefix` (checked).

## Touches
- protocol: `messages.rs`, `lib.rs` · core: `engine.rs`, `manifest.rs`
- server: `connection.rs`, `lib.rs`, `tests/attach.rs` · client: `lib.rs`
- tui: `app.rs`, `view.rs`, `lib.rs` · binary: `main.rs`

## Risks
- Lock order: the workspaces lock is always taken before the panes lock, never the other
  way round. `spawn` holds the workspaces lock across its check and `start_pane`, so a
  concurrent `close_workspace` can't leave a pane in a workspace that no longer exists.
- Adding a field to `PaneInfo` breaks every struct literal (the TUI test helper
  `app.rs:1025`, server tests). The workspace won't build again until task 6.
- `save_on_change` has to react to workspace events too, or a rename is never saved.
