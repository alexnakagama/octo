# ADR 0060: Answer buttons on push notifications

Status: Accepted (amended by [ADR 0065](0065-phone-checkbox-menus.md): no buttons for a
menu of checkboxes)
Date: 2026-12-16
Extends: [ADR 0058](0058-push-notifications.md) (push notifications),
[ADR 0052](0052-phone-reply.md) (phone reply), [ADR 0057](0057-phone-menu-choice.md)
(phone menu choice)

## Context

ADR 0058's push says that an agent is waiting. Answering still means opening the phone
view, finding the prompt and tapping there, although most answers are one of two or
three fixed choices.

## Decision

**Opt-in.** `[push] actions = true`, default false. A push gets buttons only if, when it
is sent, the phone view is served and `[web] reply` is on.

**Buttons.** If the pane shows a numbered menu, its first three options. Otherwise, at a
permission prompt, Allow (`1`) and Deny (Esc). Otherwise none. They are ntfy `http`
actions in the `Actions` header. A menu button's label is the option's text reduced to
printable ASCII without `,;"'` and cut at 40 characters, or the option's number if
nothing is left.

**Credential.** One random 128-bit token per button, in the URL's path. The buttons of
one push form a group: using any of them spends the whole group. A group expires after
30 minutes, at most 32 groups are kept (the oldest is dropped), and all of them are
dropped when the phone view is turned off. They live in memory only.

**Route.** `POST /api/act/<token>`, with no body and no cookie (the ntfy app doesn't
hold the browser's), but with `X-Octo-Reply: 1`. It answers 404 when replies are off,
403 without the header or for an unknown, used or expired token, and otherwise what the
reply route answers, including 409 for a prompt that has moved on. It goes through the
same checks as the reply route, and a menu button is stricter: `answer_prompt` checks
`state_since`, and `choose_in_wait` checks both `state_since` and the menu id, since the
same options asked again later have the same id.

No protocol change.

## Consequences

- **Whoever can read the topic can answer the agent**, including allowing a command,
  until the buttons are used or expire. This makes ADR 0058's topic secret a credential.
- With buttons on, menu option text passes through the ntfy server and is kept in its
  message store. This amends ADR 0058's "screen text is never sent", only when opted in.
- Tokens are not tied to a paired device: a read-only device (ADR 0055) doesn't restrict
  them, and revoking a device doesn't void them.
- Identical menus shown in a row without the pane's state changing share both the
  `state_since` and the menu id, so an unused button still answers the later one.
- The phone must reach the daemon (for example over Tailscale) when a button is tapped.
- Buttons are built once, when the push is sent. If the prompt changes afterwards they
  fail, and the only feedback is ntfy's error.
- A daemon restart voids the buttons of pushes already delivered.

## Deviations from the plan

The plan checked menu buttons by menu id alone, which let an unused button answer the
same options in a later wait; they also check `state_since`. Building and minting the buttons is a helper (`push::add_buttons`)
rather than inline in `push_later`, so it can be unit tested.

## Verification

Unit tests cover the token store, request parsing, the route (success then reuse,
replies off, missing header, stale prompt), button selection, label sanitizing, the
header sent to a local listener, and config parsing.

Checked by hand on 2026-12-16 with ntfy.sh, the ntfy Android app and the daemon bound
to Tailscale; reported working, including Allow, a second tap being refused and a menu
option. The `state_since` check on menu buttons was added afterwards and is covered by
an engine test only. **Not tried on iOS**, where ntfy's support for `http` actions is unverified.
