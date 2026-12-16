# ADR 0062: Start an agent from the phone

Status: Accepted
Date: 2026-12-16
Extends: [ADR 0052](0052-phone-reply.md) (reply from the phone view),
[ADR 0054](0054-reply-needs-tailscale.md) (reply needs Tailscale),
[ADR 0055](0055-device-pairing.md) (device pairing),
[ADR 0034](0034-new-agent-dialog.md) (new-agent dialog)

## Context

The phone view could answer and stop the agents that were running, but a new task had to
wait until someone got back to the computer.

## Decision

**Gates.** A new `[web] spawn` key, off by default, which does nothing unless `reply` is
on too. That gives it reply's bind check without any bind logic of its own. The device
must be paired as can-reply and the request must carry `X-Octo-Reply: 1`. There is no
separate per-device permission to start agents.

**The route** is `POST /api/spawn`, with a JSON body of at most 4 KiB:
`{"workspace": <id>, "profile": <name>, "prompt": <text>, "name": <text, optional>}`.
The daemon builds the spawn request itself: the phone can't send a command, a directory
or environment variables, only an existing workspace and a configured profile. The prompt
and name are trimmed, a blank name is left to the engine, and there is no worktree.

| Request | Result |
|---|---|
| The agent started | 200 `{"pane": <id>}` |
| Malformed or oversized body, blank prompt, `shell`, or an unknown profile | 400 |
| `spawn` or `reply` off | 404 |
| No such workspace | 404 |
| Not paired, a read-only device, or no `X-Octo-Reply` header | 403 |
| Any other engine error | 500, with the error as text |

**The status** (`/api/status` and the event stream) gains `"spawn"`, true only when this
device may start agents, and `"profiles"`, the names it can pick: the configured ones
without `shell`, and empty when `spawn` is false. `"spawn_off"` says why `spawn` is false:
`"config"` when `[web] spawn` or `reply` is off (named first, since pairing again alone
wouldn't help), `"device"` when the device is read-only, and `null` when `spawn` is true.

**The page** shows "+ New agent" when `spawn` is true, and otherwise a short note saying
what to change. After a 200 it opens the new
agent's row as soon as it appears in the status, as a `#pane=` link does
([ADR 0058](0058-push-notifications.md)). A request with no answer in 5 s is aborted, and
the page says to check the list before trying again, since the agent may have started.

There is no protocol change.

## Consequences

- **A can-reply device becomes able to start agents** as soon as `spawn` is turned on,
  including devices paired before. Revoke the ones that shouldn't.
- **There is no rate limit.** A paired device can start any number of agents. Pairing,
  Tailscale and the opt-in are the whole trust boundary.
- **The agent works in the workspace's checkout**, like the TUI dialog's first-use
  default. It can collide with agents already working there.
- A custom profile with no way to take a prompt may ignore it and start idle.

## Checked

Automated tests cover the config key, request parsing, the status fields, and the route:
a started agent receiving its prompt, the gates, and the 400 and 404 refusals. The 500
path has no test. The page was tried by hand in headless Firefox, on a loopback bind with
an isolated session and a seeded device. **It was not tried on a real phone or over
Tailscale.**

Compared with the plan: an oversized body is refused with 400 while parsing the request,
like a reply's, so the page's message for 400 also suggests shortening the prompt.
