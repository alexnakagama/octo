# ADR 0091: Board view

Status: Accepted
Date: 2026-12-23

Relates to [ADR 0026](0026-overview-cards.md) (overview cards),
[ADR 0028](0028-pr-tracking.md) (pull request tracking) and
[ADR 0032](0032-grouped-sidebar.md) (grouped sidebar).

## Context

The sidebar and the overview show what each agent is doing now, not how far its work has
got: still running, ready to review, in a pull request or merged.

## Decision

- **Prefix `B`** ("Board" in the command palette) opens a full-screen board of the agents
  of all workspaces, with five columns that are always drawn: Working, Needs you, Ready
  to review, PR open and Merged. Cards move by themselves.
- **TUI only.** Every column derives from `PaneInfo`; there is no protocol, daemon or
  config change. The rules are a pure model in `board.rs`; drawing stays in `view.rs`.
- **Column rules**, first match wins:
  1. A shell has no card.
  2. `Starting` or `Working`: Working, except `Starting` with pull request trouble, which
     is Needs you.
  3. `Waiting` for anything but a finished turn (question, permission, unknown): Needs
     you.
  4. Pull request merged: Merged.
  5. Pull request trouble, whatever the state left, exited included: Needs you.
  6. A pull request that isn't closed, also before its status is fetched: PR open.
  7. A worktree with changed files: Ready to review.
  8. `Waiting` (a finished turn with nothing to review): Needs you.
  9. Otherwise no card; the footer counts them, as in `3 idle, 1 exited`.
- **Settling.** A card enters Needs you at once and any other column, or leaves the
  board, only after its state has held, as sidebar groups do.
- **Order** in a column: longest in its state first, then by id.
- **Selection** is a pane id, so a card stays selected when it moves.
- **Keys.** `hjkl` or the arrows move, skipping empty columns; Enter focuses the agent;
  `q`, `B` or Esc close. `v` `m` `P` `f` focus the agent, close the board and run Diff,
  Merge, Pull request or Follow up. Without a worktree (`v` `m` `P`) or a pull request
  (`f`), the board stays open and says why.
- **Mouse.** A click on a card opens its agent; the wheel is `j`/`k`.
- **Cards** show the name, state glyph, age, activity, pull request or branch, lines
  added and removed, and the workspace when there are two or more. No live screen and no
  replies: the overview does both.
- **Small screens.** Under 24 cells a column (120 wide) or 8 rows, the board is one list
  under the headings of the columns that have cards. The keys are the same. In the
  columns, the selected one scrolls and any cut one says `+n more`.

## Consequences

- An agent sharing the checkout never reaches Ready to review: changes are only measured
  for worktrees.
- An agent without hooks reports no finished turn, so while waiting it sits in Needs you
  even with changes to review.
- A local squash merge removes the pane, so that agent leaves the board instead of
  reaching Merged, which holds merged pull requests.
