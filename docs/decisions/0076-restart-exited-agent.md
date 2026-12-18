# ADR 0076: Restart or resume an exited agent

Status: Accepted
Date: 2026-12-18

Builds on [ADR 0075](0075-exit-summary-card.md) and [ADR 0008](0008-session-restore.md).

## Context

The only thing to do with an exited pane was to close it. Carrying on meant
spawning a new agent, which lost its place in the sidebar and layout, and the
conversation.

## Decision

An exited pane can be started again in place, keeping its id, name, workspace,
worktree, branch and pull request.

- Protocol: `ClientMsg::Restart { pane, fresh }`, answered by `Ok` or `Error`.
  `PROTOCOL_VERSION` 27 → 28.
- `Engine::restart` reuses the restore path: it builds a `SavedPane` from the live
  pane and starts it, so resuming works exactly as after a daemon restart. `fresh`
  drops the saved conversation first.
- The pane is taken out of the map without `PaneRemoved` and added back under the
  same id, so clients keep its sidebar entry, split slot and focus.
- `seq` continues from the old pane's, so clients don't drop the new output as
  already seen. The terminal size carries over too, since clients send a size only
  when a tile changes.
- Only exited panes can be restarted (`CoreError::NotExited`). If the start fails,
  the exited pane is put back as it was.
- A resume that fails within `RESUME_GRACE` restarts fresh under the same id. This
  also replaces the daemon restore's earlier "new pane under a new id".
- Keys: on the focused exited pane, while the exit card shows, `r` resumes and `R`
  starts fresh. They don't need the prefix, as the PTY is gone and prefix `r` is
  Rename. The command palette has "Restart agent" (resume).
- CLI: `octo restart <pane> [--fresh]`.

## Consequences

- `spawned_at`, token usage, activity, todos and queued prompts start over.
- A restarted pane is marked `↻`, like one restored after a daemon restart.
- Agents that can't resume just run their command again.
- The phone view has no restart.

## Deviations from the plan

- The card hint depends on the pane: `r resume · R fresh` when the command is
  `claude`, else `r restart`. A narrow tile drops the close key and shows
  `r resume · R new` or `r restart`.
- `Command::Restart` has no prefix key (`k` is taken by "previous agent"), so
  `Command::key()` returns `Option<char>` and `Entry::Palette` keeps it out of the
  prefix menu.
- Background updates (PR, changes, base, overlaps) check that the pane is still the
  same object, not just the same id, so a replaced pane can't publish over its
  successor.
- Carrying the terminal size over was not in the plan.
