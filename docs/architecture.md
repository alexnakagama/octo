# Architecture

Decisions behind this design: [ADR 0001](decisions/0001-process-architecture.md)
(client/server), [0002](decisions/0002-screen-sync.md) (screen sync),
[0003](decisions/0003-agent-state.md) (agent state),
[0004](decisions/0004-workspace-and-protocol.md) (crates and protocol),
[0005](decisions/0005-worktree-per-agent.md) (worktree per agent),
[0006](decisions/0006-review-and-merge.md) (review and merge),
[0007](decisions/0007-daemon-notifications.md) (notifications while detached),
[0008](decisions/0008-session-restore.md) (session restore),
[0009](decisions/0009-config-file.md) (config file),
[0010](decisions/0010-initial-prompt.md) (initial prompt and `send`),
[0011](decisions/0011-tiled-layouts.md) (per-pane sizing),
[0012](decisions/0012-scripting.md) (scripting: `wait`, `capture`),
[0013](decisions/0013-attention-queue.md) (attention queue),
[0015](decisions/0015-workspaces.md) (workspaces),
[0016](decisions/0016-activity-detail.md) (activity detail),
[0018](decisions/0018-manual-splits.md) (manual splits),
[0019](decisions/0019-themes.md) (themes),
[0020](decisions/0020-theme-picker.md) (theme picker),
[0023](decisions/0023-welcome-and-dialogs.md) (welcome screen and dialogs),
[0024](decisions/0024-review-comments.md) (review comments),
[0025](decisions/0025-update-from-base.md) (update from base),
[0026](decisions/0026-overview-cards.md) (overview cards),
[0027](decisions/0027-open-pr.md) (pull requests),
[0028](decisions/0028-pr-tracking.md) (pull request tracking),
[0029](decisions/0029-overview-reply.md) (reply from the overview),
[0031](decisions/0031-command-palette.md) (command palette),
[0032](decisions/0032-grouped-sidebar.md) (grouped sidebar),
[0033](decisions/0033-slim-sidebar.md) (slim sidebar),
[0034](decisions/0034-new-agent-dialog.md) (new agent dialog),
[0035](decisions/0035-status-line-and-logo.md) (status line and living logo),
[0036](decisions/0036-scrollback-search.md) (scrollback search),
[0037](decisions/0037-diff-file-panel.md) (diff file panel and viewed marks),
[0038](decisions/0038-workspace-folder.md) (workspace folder),
[0039](decisions/0039-overlap-warnings.md) (overlap warnings),
[0040](decisions/0040-diff-design.md) (diff view design and `octo` theme),
[0042](decisions/0042-todo-progress.md) (todo progress),
[0043](decisions/0043-profile-icons.md) (profile icons),
[0047](decisions/0047-codex-support.md) (Codex hook and resume),
[0048](decisions/0048-codex-approvals.md) (Codex approval prompts and hooks),
[0051](decisions/0051-phone-view.md) (phone view),
[0052](decisions/0052-phone-reply.md) (phone reply),
[0063](decisions/0063-phone-agent-view.md) (phone agent view and quick replies),
[0064](decisions/0064-menus-without-numbers.md) (menus without numbers),
[0065](decisions/0065-phone-checkbox-menus.md) (menus of checkboxes on the phone),
[0066](decisions/0066-phone-close-agent.md) (close an agent from the phone),
[0080](decisions/0080-phone-agent-controls.md) (phone agent controls),
[0081](decisions/0081-phone-context-gauge.md) (phone context gauge and `/compact` chip),
[0082](decisions/0082-welcome-launchpad.md) (welcome launchpad),
[0083](decisions/0083-catch-me-up.md) (catch me up),
[0084](decisions/0084-sidebar-mascot.md) (sidebar mascot),
[0085](decisions/0085-sidebar-summary.md) (sidebar summary line, replaces the mascot),
[0089](decisions/0089-remote-sessions.md) (remote sessions),
[0091](decisions/0091-board-view.md) (board view).

## Processes

```
 ┌ octo (client) ┐                ┌──────────── octo server --daemon ────────────┐
 │ octo-tui      │  Unix socket   │ octo-server ──▶ octo-core ──▶ PTY ──▶ agent  │
 │ vt100 mirrors │◀──── frames ──▶│ (connections)   (Engine)     ◀── output      │
 └───────────────┘                │                                              │
 ┌ octo hook ────┐  one request   │                                              │
 │ (from agent)  │───────────────▶│                                              │
 └───────────────┘                └──────────────────────────────────────────────┘
```

- `octo` (no arguments) connects to the session's daemon, starting it if needed
  (`octo server --daemon`, which calls `setsid` so closing the terminal doesn't
  take it down), then runs the TUI. Detaching (Ctrl-B d) leaves agents running; Ctrl-B q (after a y/n confirmation) stops the daemon and every agent.
- Socket: `$XDG_RUNTIME_DIR/octo/<session>.sock` (fallback `/tmp/octo-<uid>/`),
  directory 0700, socket 0600. The daemon log is next to it: `<session>.log`.
- Saved panes: `$XDG_STATE_HOME/octo/<session>.panes.json` (fallback
  `~/.local/state/octo/`). `octo kill-server` keeps it, so the panes come back at the
  next start; `--forget` deletes it.
- Config: `$XDG_CONFIG_HOME/octo/config.toml` (fallback `~/.config/octo/config.toml`),
  read by the `octo` binary at startup ([ADR 0009](decisions/0009-config-file.md)).
  The binary writes back only `theme`, when the user applies one in the picker
  ([ADR 0020](decisions/0020-theme-picker.md)), and `sidebar_width`, when the user
  resizes the sidebar ([ADR 0092](decisions/0092-sidebar-resize.md)).
- Phone view (off by default): the daemon can also serve a status page over
  plain HTTP on the LAN, protected by the token in `<session>.web-token`, next to the
  saved panes ([ADR 0051](decisions/0051-phone-view.md)). It only reads unless
  `[web] reply` is on ([ADR 0052](decisions/0052-phone-reply.md)).
- A client and daemon with different `PROTOCOL_VERSION`s refuse each other.
  `octo kill-server` still works then: it sends the daemon SIGTERM.
- With `--host`, the client runs `ssh`, which runs `octo proxy` on the other machine;
  the proxy prints a one-line preamble and then copies bytes between stdio and the
  daemon's socket. Commands other than attach are forwarded whole over `ssh`. A lost
  link is retried, and the UI resyncs from the new `Welcome` and snapshots
  ([ADR 0089](decisions/0089-remote-sessions.md)).

## Crates

| Crate           | Owns                                                        | Entry points |
|-----------------|-------------------------------------------------------------|--------------|
| `octo-protocol` | `ClientMsg`/`ServerMsg`, framing, `PROTOCOL_VERSION`, paths | `src/messages.rs`, `src/frame.rs` |
| `octo-core`     | `Engine`: panes, PTYs, vt100 per pane, agent state, git worktrees (diff, merge, update, discard, pull requests), what the welcome screen says about a folder, the saved-panes file, workspaces | `src/engine.rs`, `src/pane.rs`, `src/worktree.rs`, `src/pr.rs`, `src/launch.rs`, `src/manifest.rs` |
| `octo-server`   | Socket listener, one task per connection, resync, periodic tasks, phone view | `src/lib.rs` (`run`), `src/connection.rs`, `src/web.rs` |
| `octo-client`   | Connect + handshake (local socket or `ssh`), autostart, typed send/recv | `src/lib.rs`, `src/remote.rs` |
| `octo-tui`      | `App` state (pure), layout/drawing, diff view, key encoding, mirrors | `src/app.rs`, `src/view.rs`, `src/diff.rs`, `src/lib.rs` (`run`) |
| `octo`          | CLI: attach, server, new, ls, send, wait, capture, diff, hook, statusline, kill-server, proxy | `src/main.rs`, `src/hook.rs`, `src/statusline.rs`, `src/proxy.rs` |

In `octo-tui`, `app.rs` holds the `App` struct and `app/` has one `impl App` file per
part of the UI (`mouse.rs`, `reviewing.rs`, …). `view.rs` holds `draw` and `view/` has
one file per part of the screen (`sidebar.rs`, `overview.rs`, …). Shared drawing helpers
are in `view/labels.rs` and `view/text.rs`; `view/hit.rs` maps the pointer to what was
drawn.

## Data flow

**Output.** Each pane's reader thread reads the PTY, feeds the server-side `vt100`
parser, bumps the pane's `seq`, and broadcasts `EngineEvent::Output`, all under the
pane lock. Each attached connection forwards events in order and skips output whose
`seq` is already covered by the last snapshot it sent. The client applies output to
its own mirror and redraws.

**Attach and resync.** A connection subscribes to engine events *before* reading
pane state, then sends `Welcome` and one `Snapshot` per pane (scrollback history,
then the visible screen). If it falls behind the
broadcast buffer (`Lagged`), it sends `Panes` plus fresh snapshots. Agents never
wait for slow clients.

**Input.** Keys are encoded to terminal bytes in the TUI (`keys.rs`), sent as
`Input`, queued per pane, and written by the pane's writer thread.

**Resize.** The client sends a default size plus the size of each visible tile. The
engine resizes only the listed panes whose size changed and emits a `Snapshot` for
each (the last client to resize a pane wins; see
[ADR 0011](decisions/0011-tiled-layouts.md)).

**Terminal queries.** The server's emulator answers cursor-position, status and
device-attribute queries, plus OSC 10/11 color queries, by writing back to the PTY.
Clients ignore queries.

**Agent state.** `AgentTracker` (pure, `agent.rs`) combines exit status > hook events
(`octo hook`, using `OCTO_PANE_ID`/`OCTO_SOCKET` from the pane's environment) >
heuristics (recent output means working; quiet after work, or a bell, means
waiting). For panes started from the `claude` profile, the engine adds the hooks to
the command line (`profile::hook_args`, unless `OCTO_AGENT_HOOKS` is off; see
[Agent setup](agents.md#claude-code)). The daemon re-evaluates the state 4× per
second. The client notifies you when an unfocused pane changes to waiting (bell and
escape sequence, see [Notifications](agents.md#notifications)). While no client is
attached, the daemon does it instead (`notify.rs`), by running a desktop notifier or
`OCTO_NOTIFY_CMD` ([ADR 0007](decisions/0007-daemon-notifications.md)). Every state
change stamps `PaneInfo.state_since` (Unix ms); `Ctrl-B a` jumps to the
longest-waiting pane, `Ctrl-B o` shows all panes by wait, and `octo ls` shows the
age ([ADR 0013](decisions/0013-attention-queue.md)). Hooks also carry an
`Activity` (`PaneInfo.activity`): one line such as `Edit src/pane.rs` or a permission
prompt, built by `octo hook` from the payload. A hook replaces it, a state change
clears it, and permission prompts sort first in the attention order
([ADR 0016](decisions/0016-activity-detail.md)). A `PostToolUse` of a todo tool also
carries a `TodoOp`; the engine applies it to the pane's list and publishes a summary,
`PaneInfo.todos` ([ADR 0042](decisions/0042-todo-progress.md)).

**Workspaces.** The engine keeps named workspaces next to the panes; each pane belongs
to one, and a session always has at least one. Clients show one at a time but get
events for all, so attention and notifications cover every workspace. `Ctrl-B g`
lists every workspace with its panes and goes to the one you pick; `Ctrl-B :` filters
agents, workspaces and commands by name ([ADR 0031](decisions/0031-command-palette.md)). Workspaces are saved
with the panes (manifest v2)
([ADR 0015](decisions/0015-workspaces.md)).

**Folders.** On the same tick as agent state, the engine reads `/proc/<pid>/cwd` of
each running shell and sends `PaneUpdated` when `PaneInfo.cwd` changes. A workspace
created without a name is renamed after the git repository found there, which sends
`WorkspaceUpdated` ([ADR 0038](decisions/0038-workspace-folder.md)).

**Welcome screen.** While the current workspace is empty, the client sends `RepoInfo`
(branch, changed files, missing commands) and `GithubInfo` (open issues, or why `gh`
can't say) for the folder a new agent would start in. The daemon answers each off the
connection and reports failures as values, never as `Error`
([ADR 0082](decisions/0082-welcome-launchpad.md)).

**Catch me up.** `CatchUp` reads the tail of the transcript the pane's hooks named and
returns the latest prompt and what the agent did since. The daemon answers it off the
connection; the TUI words it and adds what the agent needs now
([ADR 0083](decisions/0083-catch-me-up.md)).

**Save and restore.** Before accepting connections, the daemon starts every saved
pane again, reattaching its worktree and, for Claude, resuming the conversation
whose id `octo hook` reported. Octo worktrees that no saved pane owns get a shell
pane. From then on it rewrites the file whenever the saved fields change, and a last
time on shutdown, before closing the panes
([ADR 0008](decisions/0008-session-restore.md)).

**Worktree review.** Every 2 s the daemon measures each worktree's changes and how it
stands against its base branch (`PaneInfo.base`), and sends `PaneUpdated` if either
differs. From the paths measured, it then compares worktrees of one repository that
share a base branch, and lists the files they both change in `PaneInfo.overlaps`
([ADR 0039](decisions/0039-overlap-warnings.md)). The client asks for a full diff with `Diff`; `Merge`, `Update` and `Discard`
answer with a `Notice` or an `Error`
([ADR 0006](decisions/0006-review-and-merge.md)). A conflict is answered with
`MergeConflict` or `UpdateConflict` instead: only an update leaves it in the worktree
([ADR 0025](decisions/0025-update-from-base.md)). Comments on the diff, and the prompt
about conflicts, are composed in the client and sent to the agent as ordinary `Input`
([ADR 0024](decisions/0024-review-comments.md)). `OpenPr` pushes with `git` and opens
the PR with `gh`; it can take minutes, so its `Notice` or `Error` arrives after the
replies to later requests ([ADR 0027](decisions/0027-open-pr.md)).

**Pull request tracking.** Every 60 s the daemon asks GitHub (`gh api graphql`) where
each unmerged PR stands, and sends `PaneUpdated` when `PaneInfo.pr_status` changes. A
push clears the status and drops the answer to an older query. New failed checks or
requested changes notify once, and put the pane in the attention queue unless its agent
is working or has exited (`PaneInfo::needs_attention`). `PrFeedback` returns the
failing logs and review comments, which the client turns into a prompt, shows, and
sends as `Input`. `CleanUpPr` removes a merged PR's pane, worktree and branch if
nothing would be lost ([ADR 0028](decisions/0028-pr-tracking.md)).

**Phone view.** `web.rs` answers `GET` requests from the engine's `panes()`,
`workspaces()` and `capture()`. With `reply` on, `POST /api/panes/<id>/reply` types
into a pane: text through `queue()`, a permission answer through `answer_prompt()`
([ADR 0052](decisions/0052-phone-reply.md)). The daemon's main loop owns the listener: a
connection's `SetWeb` goes to it over a channel, and the resulting `WebStatus` reaches
every attached client through a `watch` channel
([ADR 0051](decisions/0051-phone-view.md)).

**Scripting.** `octo wait` sends `Wait` on a Control connection. The server subscribes
to engine events before reading the pane's state, then answers `Waited` when the
state matches (`--change` first requires leaving the starting state). `Capture`
returns the pane's screen as plain text. A client that gives up leaves its waiter
running until the state matches or the pane goes away
([ADR 0012](decisions/0012-scripting.md)).

## Threads and tasks

- Per pane: one reader thread and one writer thread (PTY I/O is blocking).
- Daemon: tokio runtime; one task per connection, plus a reader task per attached
  connection (frame reads aren't cancel-safe); one tick task; one task that
  measures worktree changes on a blocking thread; one task that saves the panes;
  unless notifications are off, one task that watches for panes to notify about, plus
  a short-lived task per notifier process; unless staying awake is off, one task that
  holds a helper process blocking automatic sleep while agents work
  ([ADR 0090](decisions/0090-stay-awake.md)); one task that polls pull requests, on a new
  thread each time. While the phone view is on, one task accepts its connections, with up
  to 16 short-lived tasks serving them. A resumed pane also gets a thread that watches it for 2 s, to start
  it fresh if resuming fails. Each `OpenPr`, `PrFeedback` and `CleanUpPr` gets a thread
  of its own, as do `ListIssues`, a `Spawn` from an issue, `RepoInfo`, `GithubInfo` and `CatchUp`.
  Shutdown doesn't wait for these threads.
- Client: one input thread (crossterm `read`), one server-reader task, and the main
  `select!` loop.

## Known limits / next steps

- Scrollback is capped at 2000 rows per pane and isn't replayed by a snapshot taken
  while the pane is on the alternate screen
  ([ADR 0002](decisions/0002-screen-sync.md#scrollback)).
- Scrollback search is plain text, done in the client. It finds nothing across a
  wrapped row, and on the alternate screen it sees only what is shown
  ([ADR 0036](decisions/0036-scrollback-search.md)).
- Layouts are manual splits that reset on detach
  ([ADR 0018](decisions/0018-manual-splits.md)); scroll and diff apply to the focused
  tile only. Mouse: click/wheel/passthrough/divider drag
  ([ADR 0014](decisions/0014-mouse-support.md)), drag the sidebar's edge to resize it
  ([ADR 0092](decisions/0092-sidebar-resize.md)), drag to sort the sidebar
  ([ADR 0086](decisions/0086-sidebar-drag-sort.md), not across the line between
  pinned and unpinned, [ADR 0094](decisions/0094-sidebar-pin.md)) or the workspace bar
  ([ADR 0087](decisions/0087-workspace-drag-sort.md)), and drag to copy a pane's text,
  done in the client from a frozen copy of its screen
  ([ADR 0022](decisions/0022-copy-selection.md)).
- A restored pane starts with an empty screen, and only Claude resumes its
  conversation ([ADR 0008](decisions/0008-session-restore.md)).
- Diff, merge, update and discard run git synchronously, stalling the client that asked.
- Merging is squash-only, into the branch the worktree started from
  ([ADR 0006](decisions/0006-review-and-merge.md)).
- Updating is manual, uses the local base branch (no fetch) and has no abort key
  ([ADR 0025](decisions/0025-update-from-base.md)).
- Pull requests need `gh` and don't work from forks
  ([ADR 0027](decisions/0027-open-pr.md)).
- PR status is polled once a minute, unknown after a push until the next poll, and not
  saved. Logs come only from GitHub Actions, and cleanup doesn't fetch
  ([ADR 0028](decisions/0028-pr-tracking.md)).
- "Catch me up" needs a hook to have named the transcript since the pane started, and
  reads only its last 16 MiB ([ADR 0083](decisions/0083-catch-me-up.md)).
- The diff view is a snapshot; `R` fetches it again. It has no syntax highlighting,
  side-by-side view or wrapping: long lines are cut
  ([ADR 0040](decisions/0040-diff-design.md)).
- Unsent review comments and viewed marks are lost on detach
  ([ADR 0024](decisions/0024-review-comments.md),
  [ADR 0037](decisions/0037-diff-file-panel.md)).
