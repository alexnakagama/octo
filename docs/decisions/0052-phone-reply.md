# ADR 0052: Reply from the phone view

Status: Accepted (amended by [ADR 0054](0054-reply-needs-tailscale.md) and
[ADR 0055](0055-device-pairing.md): the reply route takes a device cookie, not `?t=`,
and a device may be read-only; and by [ADR 0057](0057-phone-menu-choice.md): the reply
route also picks an option of the menu on screen; and by
[ADR 0060](0060-push-actions.md): a push notification's buttons answer with a
single-use token instead of a cookie; and by [ADR 0061](0061-phone-stop.md): the reply
route also stops a working agent). Extended by [ADR 0062](0062-phone-spawn.md): a
device that can reply can also start agents
Date: 2026-12-14
Amends: [ADR 0051](0051-phone-view.md) (phone view)
Extends: [ADR 0029](0029-overview-reply.md) (reply from the overview),
[ADR 0046](0046-queued-prompts.md) (queued prompts)

## Context

The phone view showed which agent was waiting, but answering it still meant going back to
the terminal. We want to answer from the phone, on the home LAN.

## Decision

The page can send a line of text to an agent, or answer a permission prompt. It is **off
unless `[web] reply = true`**. There is no runtime toggle, so changing it needs
`octo kill-server`.

**One route**, `POST /api/panes/<id>/reply?t=<token>`, with the header `X-Octo-Reply: 1`
and a JSON body of at most 4 KiB with its `Content-Length`:

- `{"since": <ms>, "text": "..."}` sends text.
- `{"since": <ms>, "key": "1" | "2" | "3" | "deny"}` presses a key; `deny` is Esc.

The HTTP is still hand-rolled, with no new dependency.

| Status | Meaning |
|---|---|
| 204 | Accepted |
| 400 | Bad JSON, both or neither of `text` and `key`, another key, or a missing or too large `Content-Length` |
| 403 | Wrong or missing token, or no `X-Octo-Reply: 1` |
| 404 | Unknown pane, or replies are off |
| 405 | Another method, or a `GET` of this route |
| 409 | The agent has moved on; nothing was sent |
| 422 | Refused, with the reason as text (a shell, an exited program, empty text, no permission prompt) |

**Text** goes through `Engine::queue`, so it is delivered like a queued prompt: pasted
with escapes removed, submitted 250 ms later, held while the agent is working or at a
permission prompt. Text may have several lines.

**Keys** go through a new `Engine::answer_prompt`. Under the pane lock it checks that
the agent is waiting, that its activity is a permission prompt and that `state_since` is
the one the page showed, then writes one byte. The new `CoreError::Stale` is the 409.

**Stale answers.** The page sends back the `state_since` of the row it showed.

**Cross-site requests.** Another site's page can't set `X-Octo-Reply` without a CORS
preflight, and octo never answers one.

**The page** shows the box under an open screen tail: a text field and Send, or
1 / 2 / 3 / Deny at a permission prompt. `/api/status` gains `reply`, and each pane
`state_since` and `activity_kind`. There is no protocol change.

## Security

- **This is write access.** Whoever has the URL can type into every agent of the session
  and approve its permission prompts, which amounts to running commands as you.
- Everything in [ADR 0051](0051-phone-view.md#security) about plain HTTP and the token
  in the URL applies to that access. Someone who reads the network's traffic gets it too.
- `X-Octo-Reply` only stops other sites' pages in a browser. It does not stop anyone who
  has the token.

## Consequences

- **204 means accepted, not delivered.** A queued text waits until the agent can take it,
  which never happens if its program hasn't turned on bracketed paste. The page doesn't
  show the queue.
- The `state_since` check of a text is made before `queue` takes the pane lock, unlike
  that of a key. A state change in between does not stop it; the queue still keeps it out
  of a permission prompt.
- `state_since` changes only with the state. A second prompt that replaces the first
  while the agent stays waiting would get the key meant for the first.
- What 1, 2, 3 and Esc do depends on the agent's UI. They weren't tried from the phone
  page against Claude Code or Codex.
- The box is hidden by profile name, so a custom command spawned under `shell` gets
  none.
- There is no rate limit, and the overlay doesn't say whether replies are on.

## Checked

Automated tests cover the engine, the request parsing, the route and a reply over the
socket to a stand-in agent. The page was rendered in headless Firefox with stubbed
responses. **It was not tried on a real phone.**
