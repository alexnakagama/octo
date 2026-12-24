# ADR 0098: Equal sidebar entries

Status: Accepted
Date: 2026-12-24

Amends [ADR 0032](0032-grouped-sidebar.md) (entry heights). Supersedes
[ADR 0093](0093-quiet-agents-keep-stats.md).

## Context

In the grouped sidebar an entry had one to three lines, by its state, its worktree and
the focus. Selecting a quiet agent or shell made it grow and moved the rows below it,
and the rest looked thin next to it. The headings, glyphs and muted names already say
which agents are quiet.

## Decision

- **Every entry has two lines**, whatever its state, worktree or focus: the name and
  badges, then the activity, todo progress and context gauge.
- **When height is short** the blank rows between groups go first, then every entry
  takes one line, then the headings go. Sizes are never mixed.
- **A shell's second line is the folder it is in**, with `~` for the home directory and
  cut at the start. It replaces the window title. An agent run by hand in the shell
  that reports its activity shows that instead. This goes for the flat list too.
- One-line entries still end with the context percentage.

No protocol, daemon, config or theme changes.

## Consequences

- Selecting an agent moves no rows.
- Quiet agents take twice the rows, so a short terminal gets one-line entries sooner.
- A worktree agent has no line for its badges. They share the name's, and the ones that
  don't fit aren't shown; a long name can hide them all.
