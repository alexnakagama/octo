# ADR 0031: Command palette

Status: Accepted
Date: 2026-12-12

## Context

Reaching an agent, a workspace or a command meant knowing its prefix key or walking
a list. The keys and the prefix menu's labels were also two separate tables that
could drift apart.

## Options considered

- One box for agents, workspaces and commands (chosen), or a filter added to the
  prefix `g` list, which would not cover commands.
- Our own matcher (chosen), or a fuzzy-matching dependency. The lists are short.

## Decision

- Prefix `:` opens a centered box of fixed size. Typing filters it; Enter or a click
  goes to the selected agent or workspace, or runs the command.
- A `Command` enum and the `GROUPS` table (`commands.rs`) feed the prefix keys, the
  prefix menu and the palette. Arrows and workspace numbers stay outside: what they
  do depends on the key.
- Every whitespace-separated term must be a case-insensitive subsequence of one
  field: an agent's name, workspace or branch, a workspace's name, or a command's
  title.
- With no query: agents in attention order with the focused one last, then
  workspaces, then commands, so prefix `:` Enter goes to the most urgent other agent.
  With a query, rows sort by score inside their group and groups by their best score.
- The selection is a row, not an index, and every edit of the query selects the first
  row. If the selected row is gone, Enter selects the first one and runs nothing.
- Commands run as their keys do, confirmations included. "Close agent" also asks,
  though prefix `x` doesn't: a wrong row is easier to hit than a wrong key.
- Only arrows, Ctrl-N/Ctrl-P and the wheel move the selection; letters are text.
- Review commands are listed only when the focused agent has a worktree.

No protocol, config or dependency change.

## Consequences

- A new prefix command needs a `Command` variant and a place in `GROUPS`, which puts
  it in the menu and the palette.
- `:` is not a `Command`, so the prefix menu doesn't list it.
- Not done: hover selection, marking matched letters, recent commands, themes as
  rows, starting an agent from typed text.
