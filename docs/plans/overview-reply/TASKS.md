# Tasks: reply from the overview
Status: not started

All code is in `crates/octo-tui/src/`. Line numbers are from before task 1.

- [ ] 1. Let several panes wait for their Enter
  - edit: `app.rs` | read: `app.rs:724-806`, `app.rs:1122-1138`, `app.rs:2278-2295`, `app.rs:4781-4864`
  - contract: `pending_enter: Vec<(PaneId, Instant, &'static str)>` — at most one entry per pane, a new paste replaces it
  - contract: `submit_review` sends or refuses every entry that is due, each with its own flash
  - contract: `paste_to_agent(&mut self, pane: PaneId, text: &str, what: &'static str) -> Option<Action>` — callers stop relabelling the entry
  - done: `cargo test -p octo-tui` (new: `enters_for_two_panes_are_both_sent`)
- [ ] 2. Keep the overview selection on its pane
  - edit: `app.rs` | read: `app.rs:893-900`, `app.rs:1263-1312`, `app.rs:3479-3535`
  - contract: `on_server` notes the selected `PaneId` before applying a message and selects its new index after; a removed pane clamps as today
  - contract: `fn overview_select(&mut self, id: PaneId)` — no-op outside the overview or for an unknown pane
  - done: `cargo test -p octo-tui overview` (new: `overview_selection_follows_its_pane`)
- [ ] 3. Open, edit and cancel a reply
  - edit: `app.rs`, `view.rs` | read: `app.rs:258-279`, `app.rs:1314-1340`, `app.rs:1539-1546`, `app.rs:1713-1726`, `app.rs:1876-1886`, `app.rs:2039-2044`, `view.rs:1865-1868`, `view.rs:2712-2720`
  - contract: `pub struct Reply { pub pane: PaneId, pub kind: ReplyKind, since: u64, activity: Option<Activity> }`, `pub enum ReplyKind { Text, Keys }`, `App.reply: Option<Reply>`; the text is in `App::input`
  - contract: `r` in `on_key_overview` opens it; refusals as in PLAN. While it is open, every key goes to `on_key_reply(&mut self, key: KeyEvent) -> Vec<Action>`
  - contract: Esc closes only the reply; paste goes to `input` for `Text` and is ignored for `Keys`; clicks and wheel are ignored; removing the pane closes it with a flash
  - contract: `overview_cols` returns 0 for the list (update its doc and test); `overview_move_rows` already treats 0 as 1
  - done: `cargo test -p octo-tui reply`
- [ ] 4. Send the reply and move on
  - edit: `app.rs` | read: `app.rs:787-806`, `app.rs:1500-1537`
  - contract: Enter on `Text` → `paste_to_agent(pane, text, "reply")`; empty text does nothing; a refusal keeps the box and its text
  - contract: `Keys` → `ClientMsg::Input` with `b"1"`, `b"2"`, `b"3"` or `b"\x1b"` for `d`; other keys do nothing
  - contract: the baseline check from PLAN runs before either; flash `"<name> has moved on, check again"`
  - contract: `fn next_to_answer(&self, sent: PaneId) -> Option<PaneId>`, then `overview_select`
  - done: `cargo test -p octo-tui reply` (stale prompt sends nothing; stale text sends on the second Enter; next agent stays selected after the answered one turns idle)
- [ ] 5. Draw the reply and its keys
  - edit: `view.rs` | read: `view.rs:1343-1361`, `view.rs:1405-1417`, `view.rs:2676-2682`
  - contract: the status line shows ` reply to <name>: <input>▏` for `Text`; `answer <name>:` with `1/2/3` choose, `d` deny, `esc` cancel for `Keys`
  - contract: the overview hint gains `r` reply; the navigator's, which shares the arm, doesn't
  - done: `cargo test -p octo-tui reply`
- [ ] 6. Check it against real agents (after: 5)
  - run `cargo run -p octo -- --session reply-test` with two Claude panes: one at a permission prompt, one with its turn finished
  - check: `1` approves and `d` denies without Enter; a text reply is submitted; the selection moves on; the card shows the command being approved
  - done: results noted here; session stopped with `octo --session reply-test kill-server`; Verify from `CLAUDE.md` passes

## Fresh session
- [ ] 7. Write `docs/decisions/0029-overview-reply.md` from `git diff` + `PLAN.md`; update the docs
  - edit: `docs/decisions/0026-overview-cards.md:43-66` (index selection and "can't answer" no longer hold), `docs/agents.md:45-48`, `docs/architecture.md:1-30` (ADR list)
  - done: records shipped behavior and deviations from `PLAN.md`; plan moved to `docs/plans/archive/overview-reply.md`
