# Tasks: Stop a working agent from the phone
Status: not started

- [ ] 1. Add `Engine::interrupt`
  - edit: `crates/octo-core/src/engine.rs` | read: `crates/octo-core/src/engine.rs:744-775` (write/answer_prompt), `:1312-1320` (shell refusal via `st.tracker.is_shell()`), `:2462-2510` (test pattern)
  - contract: `pub fn interrupt(&self, pane: PaneId, since: u64) -> Result<(), CoreError>`. Under one `lock(&pane.state)`: `state_since != since` → `CoreError::Stale`; shell → `Queue("a shell has no turns")`; `state != AgentState::Working` → `Queue("it is not working")`; else `pane.send_input(vec![0x1b])` then `self.after_input(st)`. Doc comment like `answer_prompt`'s.
  - tests: `interrupt_only_stops_a_working_agent` (stale since → Stale; Idle/Waiting → Queue; Working → Ok and Esc written), `interrupt_refuses_a_shell`
  - done: `cargo test -p octo-core interrupt`

--- session cut: core -> server ---

- [ ] 2. Accept `"key": "stop"` on the reply route (after: 1)
  - edit: `crates/octo-server/src/web.rs` | read: `crates/octo-server/src/web.rs:906-956` (ReplyBody, reply_to, perform), `:959-973` (outcome), `:1762-1816` (Rig), `:2026-2071` (test pattern)
  - contract: in `reply_to`'s key branch, `"stop"` maps to `engine.interrupt(pane, answer.since)` (directly, or via a new `Act::Stop` handled in `perform`, whichever keeps `perform` the one dispatch point). Other keys are unchanged, and unknown keys are still 400.
  - tests: `the_reply_route_stops_a_working_agent`: a pane in Working state → 204; a stale `since` → 409; an idle pane → 422; a read-only device → 403 (reuse the `read_only_devices_cannot_reply` setup at `:1909`). Extend `parses_the_reply_request` (`:1380`) if it lists the keys.
  - done: `cargo test -p octo-server the_reply_route`

--- session cut: server -> page ---

- [ ] 3. Stop button on the phone page (after: 2)
  - edit: `crates/octo-server/src/web/index.html` | read: `crates/octo-server/src/web/index.html:286-300` (keys row), `:342-372` (showReply, setSending, post), `:486-496` (row state from status)
  - contract: `row.working = pane.state === "working"` next to `row.prompt`. A `row.stop` button (class `deny` styling or a new `.stop`) is pushed onto `row.buttons` so `setSending` disables it. It shows when `row.canReply && row.working` and the reply area is visible. First tap: text becomes "Confirm stop?", armed for 3 s (`setTimeout` resets it). A tap while armed → `post(id, row, { key: "stop" })`. Disarm on any status update that clears `row.working`. While working, the text box stays as it is (queued replies still work).
  - test: add `assert!(PAGE.contains(r#"key: "stop""#))` beside the checks at `crates/octo-server/src/web.rs:2236`
  - done: `cargo test -p octo-server page`

## Fresh session
- [ ] 4. Write `docs/decisions/0061-phone-stop.md` from `git diff` + `PLAN.md`; add a forward link line to `docs/decisions/0052-phone-reply.md`
  - done: records shipped behaviour, the hook/queue caveats from PLAN Assumptions, and that it was not tried on a real phone (if so)
- [ ] 5. Verify: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
