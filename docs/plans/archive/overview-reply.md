Status: done 2026-12-12
# Reply from the overview
**Goal:** answer agents one after another from the overview (`Ctrl-B o`): `r` opens a reply on the selected card, sending moves on to the next waiting agent.   **ADR:** to write (0029); amends [0026](../../decisions/0026-overview-cards.md)
## Decisions
- The reply is `App.reply: Option<Reply>` on top of `Mode::Overview`, not a new `Mode`: drawing, hit-testing and fading keep working, and `Mode` stays `Copy`.
- Two kinds, chosen when it opens. `Keys` if the activity is `Permission`: `1`/`2`/`3` are sent as is, `d` sends Esc (deny). Anything else is `Text`: one line, pasted, then Enter 100 ms later as for a review.
- `Esc` always cancels the reply and returns to the overview, so denying needs its own key (`d`).
- `r` is refused, with a flash, for agents that are working or exited, and for shells.
- A reply remembers `state_since` and the activity from when it opened. `Keys` refuses and closes if either changed or the agent isn't waiting. `Text` refuses if `state_since` changed, but keeps the text and takes the new baseline, so a second Enter sends. It ignores activity-only changes: Claude's idle notification follows `Stop` without a state change.
- `Keys` is refused in the list layout, which doesn't show the prompt. `overview_cols` becomes 0 there.
- Next agent: the one after the answered agent in `waiting_by_age()`, wrapping as `Ctrl-B a` does, `Waiting` only (no PR trouble). If there is none, the selection stays.
- The overview selection follows its pane when the order changes. Answering removes the agent from the front of the order, so an index would slide to another card.
- `pending_enter` becomes a list: with one slot, replying to B within 100 ms of A drops A's Enter.
## Assumptions
- ⚠ Claude Code's permission prompt acts on a digit without Enter, and on Esc as deny. Task 6 checks it live.
- ⚠ Agents without hooks (Codex) never report a permission prompt, so they get `Text`, whose Enter could accept one. Reviews have the same limit; the card shows the screen.
- No protocol, config or dependency change.
- Out of scope: multi-line replies, cursor movement in the input, replying to several agents at once, PR follow-up from a card.
## Touches
- `crates/octo-tui/src/app.rs`, `view.rs` (modify)
- `docs/agents.md`, `docs/architecture.md`, `docs/decisions/0026-overview-cards.md` (modify), `docs/decisions/0029-overview-reply.md` (new)
## Risks
- Any input makes the daemon mark a waiting agent idle and clear its activity (`agent.rs:74`, `pane.rs:60`). A digit the prompt ignores (`3` with two options) leaves the prompt up on an agent octo calls idle; `r` then opens `Text`, whose Enter could approve it.
- Small cards may cut off the top of a prompt, so the command being approved may not be visible. The activity is only Claude's message, which may not name it.
- An update still in flight from the daemon can't be detected: the check covers what the client has seen.
