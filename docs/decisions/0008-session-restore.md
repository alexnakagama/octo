# ADR 0008: Session restore

Status: Accepted
Date: 2026-12-11

## Context

Panes lived only in the daemon's memory. A crash, a reboot or `octo kill-server`
lost the list of agents, their conversations and which worktree belonged to whom.
The worktrees and branches of [ADR 0005](0005-worktree-per-agent.md) stayed on disk
with no pane to review or merge them from.

## Options considered

### A. Keep the agent processes alive across daemon restarts
Nothing would be lost, but it needs a supervisor process per pane to hold the PTY,
and it still doesn't survive a reboot.

### B. Save the list of panes and start them again (chosen)
Agents are restarted, not preserved: the screen and any running command are lost.
It's one small file, and Claude Code can take up its own conversation again.

### C. Restore only on request (`octo restore`)
No surprise processes at startup, but one more thing to remember, and the daemon
would have to avoid overwriting the saved list until you decide.

## Decision

**Option B**, restoring automatically.

### The saved file

- `$XDG_STATE_HOME/octo/<session>.panes.json` (fallback `~/.local/state/octo/`).
  The runtime directory is wiped on reboot, so it can't live next to the socket.
- JSON with a `version` field, readable and fixable by hand. Written atomically
  (temporary file, sync, rename), mode 0600.
- It holds each pane's name, profile, requested command, working directory,
  worktree and agent conversation id, plus the repositories that have had worktree
  panes. Pane ids aren't saved; restored panes get new ones.
- The requested command is usually empty, meaning "the profile's own", so hook and
  resume arguments are rebuilt on each restore.
- `octo-core/src/manifest.rs` reads and writes it. `octo-server` decides when.

### Saving and restoring

- The daemon restores after binding the socket and before accepting connections, so
  the first client sees every pane. The bind also keeps two daemons of a session off
  the same file.
- It saves after pane changes, collected for 100 ms, and only if a saved field
  differs.
- On shutdown the save task does a last save and exits *before* the engine closes the
  panes, so closing them doesn't empty the file.
- If the file can't be read or understood (unknown version, bad JSON), the daemon
  logs it and neither restores nor saves, so the file is never overwritten.
- A pane that fails to restore is logged and dropped from the file. Its worktree, if
  it still exists, comes back as an orphan at the next start.
- `kill-server` waits for the daemon to exit and keeps the file.
  `kill-server --forget` then deletes it.

### Worktrees

- Reattach, never recreate. If the directory is gone but the branch exists, it is
  checked out there again. If the branch is gone, the restore fails.
- Octo worktrees (`<repo>/.octo/worktrees/*`) that no saved pane owns are restored
  as `shell` panes, so review, merge and discard work as usual. Their base branch is
  whatever the repository has checked out, and their base commit the merge base with
  it. Worktrees on a detached HEAD are ignored.

### Resuming conversations

- Claude only. `octo hook` reads `session_id` from the JSON that Claude Code pipes to
  its hooks and sends it with the event (`ClientMsg::Hook { session }`). The restored
  pane runs `claude … --resume <id>`. Codex and shells start fresh in the same
  directory.
- Reading the payload never holds up the agent: it is skipped on a terminal, capped
  at 64 KiB and 200 ms, and any failure just means no id.
- A pane with a custom command is resumed only if the command runs the profile's
  program and doesn't already choose a conversation (`--resume`, `-r`, `--continue`,
  `-c`).
- If a resumed agent exits with an error within 2 s (say, the conversation no longer
  exists), it is replaced by a fresh one, under a new pane id.

### Protocol

`ClientMsg::Hook` gained `session` and `PaneInfo` gained `restored`, shown as `↻`
before the pane's name. `PROTOCOL_VERSION` is 4.

## Consequences

- Gains: agents, their worktrees and Claude conversations survive restarts, and no
  octo worktree is left without a pane.
- Restarting the daemon no longer gives you a clean session; use
  `kill-server --forget` or close the panes.
- `--forget` also discards the list of repositories, so the worktrees it leaves on
  disk aren't picked up again until a new worktree pane uses the same repository.
- Panes that had already exited are started again.
- Screen contents and scrollback aren't saved.
- Every saved pane starts at once, however many there are.
- Without hooks (`OCTO_AGENT_HOOKS=off`, or a custom command without
  [manual setup](../agents.md#manual-setup)) there is no id, so Claude starts a new
  conversation.
- An orphan's guessed base can be wrong if the repository has since switched
  branches. Check the diff before merging.
- Revisit if: another agent can resume by id (extend `profile::resume_args`), or
  starting many agents at once becomes a problem.
