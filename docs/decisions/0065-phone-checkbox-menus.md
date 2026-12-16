# ADR 0065: Menus of checkboxes on the phone

Status: Accepted
Date: 2026-12-16
Amends: [ADR 0057](0057-phone-menu-choice.md) (menus of checkboxes were refused),
[ADR 0060](0060-push-actions.md) (push buttons)
Extends: [ADR 0064](0064-menus-without-numbers.md) (menus without numbers)

## Context

Claude Code's multi-select question shows its options as checkboxes, with a confirming
row under them: `Submit`, or `Next` when more questions follow.

```
  ❯ 1. [ ] Logging
           Record events and messages
    2. [✔] Metrics
           Collect counters and measurements
    3. [ ] Type something else
       Submit

  ↑/↓ to navigate · space to toggle · esc to cancel
```

ADR 0057 refused these menus, so the phone showed nothing and the question had to be
answered at the computer. Tried on Claude Code 2.1: a digit ticks its option without
moving the cursor, Space ticks the option under the cursor, and Enter on the confirming
row confirms. Two characters in one write (`23`) are both dropped, taken as typed text,
while a character between arrow keys is read as a key.

## Decision

**Detection.** `prompt::menu` accepts a numbered menu whose options all start with a
checkbox (`[ ]`, `☐` unticked; `[✔]`, `[✓]`, `[x]`, `☒` ticked). Under the last option
there must be an indented row in line with the checkboxes: the confirming row. An
option's description is indented further and is not taken for it. The cursor may be on
an option or on that row, and `selected` is then `options.len()`. `Menu` gains
`checks: Option<Checks>`, with each option's state and the confirming row's text. The
id still hashes the labels only, without the checkboxes.

**Answering.** The reply route takes `{"since", "menu", "check": [n, …]}`: the options
to have ticked, the rest unticked. `Engine::check` reads the menu under the pane lock as
`choose` does, then writes in one go, for each option whose state differs, the arrow
keys from the cursor to it and a Space, then the arrows to the confirming row and Enter.
Space, not a digit, so there is always an arrow key between two characters. Ticking an
option that asks for text (`Type something…`, `Other`) is refused with 422, since it
opens a text field; unticking it is allowed. `choose` on a menu of checkboxes is a 422.

**The page** shows a toggle per option (☐ / ☑ and the label), starting from the
state on screen, a button named after the confirming row that sends the ticks, and
Cancel. The free-text option is disabled unless it is already ticked.

**Push buttons** are not offered for a menu of checkboxes: one tap can't pick several.

`/api/status` gains `menu.checked` and `menu.action` (`null` for other menus). No
postcard change, so `PROTOCOL_VERSION` is unchanged.

## Consequences

- The keys assume the screen's cursor and ticks are what they were when the menu was
  read under the lock. A key pressed at the computer in between can make the phone's
  ticks land one row off, as with ADR 0064's arrows.
- A layout with a different confirming row, or checkboxes on only some options, is not
  found, and the phone offers no buttons for it, as before.
- An option that needs text still has to be answered at the computer.
