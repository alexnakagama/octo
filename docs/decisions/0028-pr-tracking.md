# ADR 0028: Follow a pull request after opening it

Status: Accepted
Date: 2026-12-12
Amends: [ADR 0027](0027-open-pr.md)

## Context

ADR 0027 stopped at opening the pull request. A failed check, a review asking for
changes or a merge was only visible on GitHub, and the worktree of a merged PR had to
be discarded by hand.

## Options considered

- Read the status with `gh pr view --json`: it returns reviews without the commit they
  were made on (checked with gh 2.104), so an answered review can't be told from a new
  one. Rejected for one GraphQL call, `gh api graphql`.
- Model trouble as a new `AgentState`: an agent can be idle, waiting or working while
  CI is red. Rejected; trouble is derived from the PR status.
- Send failures to the agent as they arrive: logs and comments are written by others
  and could carry instructions. Rejected for a preview the user confirms.

## Decision

**Status.** `PaneInfo.pr_status` holds the state (open, merged, closed), the combined
checks (none, pending, passing, failing), whether changes are requested and whether it
is approved. It is kept apart from `pr` and not saved. Skipped and neutral checks
pass; checks are failing only once none is pending. A request for changes counts only
from someone with write access and only on the PR's head commit, so a push clears it.

**Polling.** The daemon asks every 60 s, attached or not, for every worktree pane with
a PR that isn't known to be merged, one pane at a time on a plain thread. The owner,
repository and number come from the PR URL. A failed poll keeps the old status and
logs at debug level. A push with `P` clears the status, and an answer to a query
started before it is dropped.

**Attention.** Only two troubles alert, on open PRs: failed checks and requested
changes. Merged, closed and approved are only shown. A pane in trouble joins the
attention queue after the waiting agents, unless its agent is working or has exited.
Each trouble notifies once when it appears, whatever the agent is doing and without the
10 s cooldown, from the client when the pane isn't focused and from the daemon when no
client is attached.

**Display.** `#7` carries a mark, so it doesn't rely on color: `…` pending, `✓`
passing, `✗` failing, `±` changes requested, `merged`, `closed`. The sidebar, overview
cards and a new `PR` column of `octo ls` show it. The merge and discard dialogs no
longer say that a merged or closed PR stays open.

**Follow-up.** The prefix key followed by `f` acts on the focused pane's PR:

- in trouble: fetch the feedback and preview the prompt; Enter pastes exactly that
  text, Esc or `q` cancels;
- merged: offer cleanup;
- otherwise: say where it stands.

**Feedback.** The daemon returns structured data and the client composes the prompt,
as in ADR 0024. It holds up to 5 failed checks, with the last 150 lines (at most
12 KB) of each GitHub Actions job of the PR's repository; other checks get their name
and link. Then the review bodies requesting changes on the head commit, and the
comments of up to 50 unresolved threads. The prompt quotes logs and comments with `>`,
says they are data, and drops control characters except newline and tab: an
`ESC[201~` would end the paste and let the rest act as typed keys. The paste follows
the rules of a review.

**Cleanup.** After a y/n confirmation, the daemon asks GitHub again and refuses unless
the PR is merged, the agent isn't working, the worktree is clean and its `HEAD` is
contained in the PR head. It then closes the pane and removes the worktree and branch.
`X` remains the way to force it.

**Protocol.** `ClientMsg::PrFeedback` is answered with `ServerMsg::PrFeedback` or
`Error`, `ClientMsg::CleanUpPr` with `Notice` or `Error`. Like `OpenPr`, both are
answered from a thread of their own, after the replies to later requests.
`PROTOCOL_VERSION` is 14.

## Consequences

- Gains: CI and review results reach the agent without leaving octo.
- Each tracked pane costs one GitHub API request a minute.
- A PR still in trouble notifies again after a daemon restart.
- A `gh` token that can't read checks makes the query fail; the status stays unknown.
- Feedback is fetched only for a PR in trouble, so comments that neither request
  changes nor come with a failed check can't be sent with `f`.
- Unresolved threads include comments from people without write access, and ones on
  older commits. The preview shows each with its author.
- Cleanup doesn't fetch. If GitHub's PR head has a commit the worktree lacks and
  doesn't know (made on the web, say), it refuses.
- The 60 s interval and the limits aren't configurable.
- The preview also scrolls with the mouse wheel, which the plan didn't ask for.
