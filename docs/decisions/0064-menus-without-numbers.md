# ADR 0064: Menus without numbers

Status: Accepted
Date: 2026-12-16
Amends: [ADR 0057](0057-phone-menu-choice.md) (choose from an agent's menu on the phone)

## Context

An agent started from the phone ([ADR 0062](0062-phone-spawn.md)) in a folder Claude
Code doesn't trust yet stops at its trust dialog. In Claude Code 2.1 that dialog has no
numbers:

```
 ❯ No, exit
   Yes, I trust this folder

 enter to confirm · esc to cancel
```

ADR 0057 only finds numbered menus, so the phone offered no buttons. A typed reply ends
with Enter, which confirms the highlighted "No, exit" and quits the agent. Typing `2`
does nothing; Down and Enter, sent in one write, pick the second row.

## Decision

**Detection.** `prompt::menu` still tries a numbered menu first. Failing that, it reads
a menu without numbers, with a stricter shape, because a cursor in front of text is
common (Claude Code's own prompt box is `❯ <text>`):

- the last row, apart from a rule under it, is a footer (it mentions esc or enter);
- one or more blank rows sit between the footer and a block of 2 to 9 rows;
- a blank row sits above the block, inside the 12 rows read;
- exactly one row of the block starts with the cursor `❯` or `›`, then spaces;
- every other row is indented to the column where the cursor row's label starts.

Options are numbered by position, from 1, so the reply route and push buttons
([ADR 0060](0060-push-actions.md)) keep their `n`. `Menu` gains `numbered`.

**Taller numbered menus.** A numbered menu is now read on the whole screen, not only the
bottom 12 rows. A question whose options have long descriptions wraps past 12 rows, so
the second question of a prompt was often not found while the first one was. What keeps
output from being read as a menu is unchanged: under option 1 there may only be options,
indented rows, blank rows and the footer.

**Choosing.** For a numbered menu the digit is typed, as before. Otherwise
`Engine::choose` writes Up or Down once per row between the cursor and the option, then
Enter, in one write, under the pane lock like the digit. The menu id check still refuses
a menu that changed.

**The page** shows each option's label on its button when the menu has no numbers,
since the screen shows none to match. `/api/status` gains `menu.numbered`. No postcard
change, so `PROTOCOL_VERSION` is unchanged.

## Consequences

- Fails closed: a dialog drawn any other way (in a box, with descriptions under the
  options) is not found, and the phone offers no buttons for it, as before.
- The arrow keys assume the cursor is where the screen showed it when the menu was read.
  If the user moves it on the computer in between, the id is the same and a wrong row
  can be picked. The same race exists for a typed digit's stale screen, and is short.
- The text box can still type into such a dialog; Enter then confirms the highlighted
  option.
