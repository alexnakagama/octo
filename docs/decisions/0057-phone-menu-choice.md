# ADR 0057: Choose from an agent's menu on the phone

Status: Accepted. Amended by [ADR 0064](0064-menus-without-numbers.md) (menus without
numbers, picked with the arrow keys; a numbered menu may take the whole screen), and by
[ADR 0065](0065-phone-checkbox-menus.md) (menus of checkboxes are answered too).
Date: 2026-12-16
Amends: [ADR 0051](0051-phone-view.md) (phone view),
[ADR 0052](0052-phone-reply.md) (reply from the phone view)

## Context

The phone view answered a permission prompt with fixed 1 / 2 / 3 / Deny keys, which say
nothing about what each key does, and offered only a text box for a question or a plan
approval. Claude Code reports question and plan menus as an ordinary notification or
stop, so no hook says that a menu is up. Only the screen does.

## Decision

**Detection** reads the visible screen with a pure function, `prompt::menu` in
`octo-core`. A menu is two or more rows numbered from 1 without gaps, with the cursor
(`❯`, `›` or `>`) on exactly one of them, within the bottom 12 rows and with only blank
rows, a footer and the rule under that footer below it. A numbered list in an agent's
output has no cursor and is not one. The label of an option is its first row, without a
trailing `(y)` or `(esc)`.

**On demand.** `Engine::menu` scans under the pane lock, and only while the pane is
waiting or idle. Idle is included because answering makes the pane idle, and the next
question of a multi-question prompt comes up without any hook. `/api/status` calls it and gains per pane `"menu": {"id", "selected",
"options": [{"n", "label"}]}` or `null`. Nothing is added to `PaneInfo`, so
`PROTOCOL_VERSION` is unchanged.

**Choosing** uses the reply route of ADR 0052, with two more bodies:

- `{"since": <ms>, "menu": "<id>", "choose": <n>}` types the digit `n`.
- `{"since": <ms>, "menu": "<id>", "cancel": true}` sends Esc.

`text`, `key` and `menu` exclude each other, and `menu` takes exactly one of `choose` or
`cancel: true`; anything else is 400. A number that is not an option, or is above 9, is
422. Read-only devices see the menu and get 403 on a choice.

**Stale answers.** `id` is a hash of the option labels, without the cursor.
`Engine::choose` detects the menu again and compares the id under the same pane lock
that sends the key. No menu, another menu, an agent that is working, or the menu that
was answered less than a second ago (a double tap, before the agent redraws) is 409.
`since` is still required in the body but is not compared for a menu.

Digits were chosen over arrows and Enter: they work in both agents, and the emulator
doesn't expose the cursor-key mode that arrows would need.

**The page** shows a detected menu as one numbered button per option (the labels are read in the tail) plus Cancel, in place of the
text box and the keys. An option whose label starts with "Type something" or "Other"
brings back the text box once it has been picked. Without a detected menu, a permission
prompt still gets 1 / 2 / 3 / Deny.

## Consequences

- **The queue can still paste into a menu.** `deliver` holds queued text only at a
  permission prompt, so text queued earlier, or sent to the route by hand, can land in
  a question or a plan approval. The page only hides its text box.
- **Multi-select menus are not supported.** Rows with checkboxes are not detected, so
  they get no option buttons.
- **The id only tells apart menus with different labels.** This closes ADR 0052's
  "second prompt gets the first's key" when the second prompt words its options
  differently. Two prompts in a row with the same labels (say, the same Yes / No for
  two commands) share an id, and a late tap answers the second one.
- **The fallback keys are positional.** In Claude Code 2.1.348 a permission prompt's
  option 3 can be "Yes, and switch to auto mode", with No at 4. When such a prompt isn't
  detected, the 3 key approves and changes the mode. Deny (Esc) is unaffected.
- Plan approval's free-text option is "Tell Claude what to change", which doesn't match
  the text-box rule: picking it from the phone doesn't bring back the box through that
  rule.
- Options above 9 are listed but can't be picked.
- Detection depends on how the agents draw their menus. A redesigned one is not found,
  or loses options.
- `/api/status` takes each waiting pane's lock once more and scans its screen on every
  2 s poll.

## Verification

Unit tests cover the detector, `Engine::menu` / `choose` and the route. The Claude Code
fixtures (question, plan approval, permission) are captures from 2.1.348, where a digit
picks at once in all three; the Codex case uses the existing approval fixture. The page
was rendered headless with a stubbed status. **Tapping from a real phone was not
tried.**
