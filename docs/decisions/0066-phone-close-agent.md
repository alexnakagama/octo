# ADR 0066: Close an agent from the phone

Status: Accepted
Date: 2026-12-16
Amends: [ADR 0061](0061-phone-stop.md) (stop a working agent from the phone),
[ADR 0063](0063-phone-agent-view.md) (full-screen agent view and quick replies)

## Context

The phone view could start an agent, answer it and stop its turn, but not get rid of it.
An agent that was no longer wanted stayed until someone closed it from the TUI.

## Decision

**The route.** `POST /api/panes/<id>/close` calls `Engine::close`, as the TUI's
`ClientMsg::Close` does: the pane is killed and removed, and its worktree is cleaned up.
A worktree with uncommitted changes is kept, as is a branch with commits.

It is a route of its own and not a reply key, because closing isn't a reply. It has the
reply route's gates: replies turned on, Tailscale ([ADR 0054](0054-reply-needs-tailscale.md)),
a paired device that isn't read-only ([ADR 0055](0055-device-pairing.md)), and the
`X-Octo-Reply` header.

| Request | Result |
|---|---|
| Pane closed, nothing kept | 204 |
| Pane closed, worktree or branch kept | 200 with the notice as plain text |
| Replies off, or no such pane | 404 |
| Read-only device, or no `X-Octo-Reply` | 403 |
| Any other engine error | 422 with the error as plain text |

**The page** shows a red "Delete agent" button with the reply controls in the agent view.
The first tap turns it into "Delete agent? Tap again" for 3 seconds, and a tap in that
time sends the request. On 200 or 204 the view closes. The cards in the list have no
button, so a stray tap while scrolling can't delete an agent.

There is no protocol change.

## Amendments

- **ADR 0061** made Stop the phone's way to halt an agent, as a reply key that leaves the
  pane in place. Stop is unchanged; ending the pane itself is now possible too, through
  the separate route above.
- **ADR 0063** put the tail, diff and reply controls in the view. The reply controls now
  also hold Delete, and a successful delete is one more thing that closes the view.

## Consequences

- **There is no undo.** Two taps within 3 seconds kill the agent, working or not.
- The close request carries no `since`, unlike Stop. It closes the pane even if its state
  changed after the page last saw it.
- Worktree cleanup runs git synchronously inside the async handler, as spawning already
  does.

## Checked

Automated tests cover parsing the request and the route (204, 403 for a read-only device
and for a missing header, 404 for replies off and for a pane already closed), plus string
checks for the page's wiring. No route test covers the 200 or 422 responses. **The page's
JavaScript isn't run by tests, and it was not tried on a real phone.**

Compared with the plan:

- **Shell and exited panes have no Delete button**, though the plan allowed closing
  shells. The button lives in the reply controls, which the page hides for both. The
  route itself does not refuse them.
- **The "kept" notice is effectively unseen.** On a 200 the page writes it into the row's
  note and closes the view at once, and the row goes away with its pane. A user who
  deletes an agent with uncommitted changes or commits is not told on the phone that the
  worktree or branch is still there.
