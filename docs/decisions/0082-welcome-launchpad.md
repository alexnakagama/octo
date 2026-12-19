# ADR 0082: Welcome launchpad

Status: Accepted
Date: 2026-12-18

Amends [ADR 0023](0023-welcome-and-dialogs.md) (what the welcome screen shows and what
goes first when rows run out) and [ADR 0035](0035-status-line-and-logo.md) (the logo
blinks, and can be stilled). Builds on [ADR 0079](0079-start-from-issues.md) (start from
issues).

## Context

The welcome screen didn't say where a new agent would start, what state that repository
was in, or whether the tools an agent needs were there. A missing `claude` or a logged
out `gh` showed up only after trying.

## Decision

**Info row.** Under the tagline:
`~/code/octo · ⎇ master · 3 changed · 4 issues (Ctrl-B I)`.

- It describes the folder a new agent starts in by default, not one being typed in the
  form.
- The folder is known at once. The rest fills in on the same row, so late replies don't
  move the form.
- No changes and no issues are left out, as is the branch on a detached HEAD. The count
  shows as `100+` from 100, where `issue::list` stops.
- When it is too wide, the issues go first, then the changes, then the start of the
  folder.

**Problem row.** One, in the `warn` color, only when something is wrong. The first that
applies: git missing, the chosen profile's command missing, `gh` missing, `gh` not
logged in.

- A missing agent is reported only while it is the one chosen in the form: someone who
  only uses Claude isn't told about Codex.
- `gh` runs, and is reported on, only if the repository has a `github.com` remote. GitHub
  Enterprise remotes count as none.
- "Not logged in" is recognised by `gh auth login` in gh's error text. Any other failure
  shows nothing.
- Commands are looked up on the daemon's `PATH`, or the profile's own, since that is what
  panes get.

**Two requests.** `RepoInfo` (local) and `GithubInfo` (network), so a slow `gh` doesn't
hold back the branch. `PROTOCOL_VERSION` 31 → 32.

- Both are answered off the connection, on a thread each: `git status` can be slow too.
- They never answer `ServerMsg::Error`, which the client would flash and could take for a
  failed spawn. Failures are values.
- The client asks when the welcome screen appears, when its folder changes and when the
  form opens. It doesn't poll, and drops replies for another folder.
- The issue count reuses `issue::list` instead of a new `gh` query.

**Issues from the form.** The open form ignores the prefix key, so on the welcome screen
it now takes one chord, prefix `I`.

- With text in the task field it flashes "clear the task to pick issues" and keeps the
  form.
- Any other key after the prefix does nothing.

**Blink.** The octopus shuts its eyes for 2 animation frames in every 40.
`animations = false` stops the blink and the tentacles; before, the logo ignored it.

**Short screens.** The heading, form and key hints come first. What is left goes to the
problem row, then the info row, the tagline, the logo, and last the blank lines between
them.

## Consequences

- At 80 columns with the sidebar showing, a row like the example doesn't fit, so the
  issue count and its key hint are left out. It takes a wider terminal or a short folder
  and branch.
- The row can be stale: a commit, a branch switch or an installed tool shows only after
  one of the three moments above.
- With the form closed, a missing agent isn't reported.
- A reworded `gh` message makes a logged out `gh` show nothing.

## Checked

Tests cover the protocol round trip, reading the repository and GitHub state (with a fake
`gh`), both requests on both kinds of connection, the client's asking and keys, and the
rows at several sizes, 80x24 among them.

**Not tried:** by hand in a real terminal, or against the real `gh`.
