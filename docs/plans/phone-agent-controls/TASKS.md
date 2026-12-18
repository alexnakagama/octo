# Tasks: phone agent controls
Status: not started

`PAGE` = `crates/octo-server/src/web/index.html`. `JS` = `sed -n '/<script>/,/<\/script>/p' PAGE | sed '1d;$d' | node --check -`

- [ ] 1. Add the `⋯` button, the sheet and the toast, and move Delete into the sheet
  - edit: `PAGE`, `crates/octo-server/src/web.rs` | read: `PAGE:162-191`, `PAGE:263-368`, `PAGE:425-523`, `PAGE:607-617`, `PAGE:731-775`, `web.rs:2755-2765`
  - contract: `row.more` (`button.more`, label "Agent options", 48×48, top right, mirrors `.back`); `.open .head` gets 56px right padding
  - contract: `row.canDelete = status.reply` set in `fillRow`; `showReply` sets `row.more.hidden = row.tail.hidden || !row.canDelete`
  - contract: `<dialog id="sheet">`: agent name, "Stops the agent and removes it. Uncommitted changes and commits are kept.", Delete, Cancel, `.note`
  - contract: `openSheet(row)` blurs the input, resets note and confirm; `closeSheet()` disarms; `closeView()` calls `closeSheet()` first
  - contract: the `keydown` listener returns early while `sheet.open`; keep its `closeView` line and the `popstate` line, tests match them
  - contract: `closeAgent(id, row)` disables Delete while sending; 200 → `toast(body)`; errors go to the sheet's note, only if it still shows `row`
  - contract: `toast(text)` uses `setText` on `#toast` (`role=status`), above the view, hides after 6 s or on tap
  - contract: drop `row.close`, `row.closing`, `disarmClose(row)` and the `.reply .close` CSS; the confirm state lives with the sheet
  - contract: the sheet slides up, with no animation under `prefers-reduced-motion`; bottom padding includes `env(safe-area-inset-bottom)`
  - contract: `page_deletes_an_agent` also asserts `sheet.showModal()` and `toast(`
  - done: `JS && cargo test -p octo-server page_`
- [ ] 2. Turn the reply box into a one-line bar (after: 1)
  - edit: `PAGE`, `crates/octo-server/src/web.rs` | read: `PAGE:111-143`, `PAGE:316-338`, `addReply`, `showReply`, `setSending` and `post` in `PAGE`
  - contract: `row.compose` (`div.compose`) is one rounded row: textarea, Stop, Send; chips stay above it, keys, options and note outside it
  - contract: textarea `rows = 1`, 16px font (smaller makes iOS zoom), `resize: none`, no border of its own; the bar shows focus
  - contract: `growInput(row)`: height to `auto`, then `min(scrollHeight, 132)` px; scrolls beyond; does nothing while hidden
  - contract: call it on `input`, after `post` clears the text, and when `showReply` shows the box
  - contract: Send is a 44px round `↑` with `aria-label="Send"`; Stop reads "Stop", then "Stop?" for 3 s
  - contract: `row.compose.hidden` only when textarea and Stop are both hidden; Stop alone sits at the right
  - contract: no Enter handler; new test `page_grows_the_reply_box` asserts `growInput(row)` and `aria-label", "Send"`
  - done: `JS && cargo test -p octo-server page_`
- [ ] 3. Update the README's phone view text
  - edit: `README.md` | read: `README.md:343-385`
  - contract: `⋯` deletes any agent, shells and exited included, on can-reply devices; the reply bar grows; Enter adds a line
  - done: `grep -n '⋯' README.md`
- [ ] 4. Try it in a browser at phone width (after: 2)
  - contract: own `--session` and a temporary `XDG_CONFIG_HOME` with `[web] reply = true`, `bind = "127.0.0.1"`, a free `port`; kill that server after
  - contract: check long text growing and shrinking after Send, Stop's confirm, a permission prompt, and Escape with the sheet open
  - contract: delete a shell, an exited agent and an agent with uncommitted changes (toast shows)
  - done: each case is noted here as passed or failed; real iOS and Android stay marked untested unless the user tries them

## Fresh session
- [ ] 5. Write `docs/decisions/0080-phone-agent-controls.md` from `git diff` + `PLAN.md`, and link it at `docs/architecture.md:47`
  - done: records shipped behavior and deviations from `PLAN.md`; full Verify from `CLAUDE.md` passes
