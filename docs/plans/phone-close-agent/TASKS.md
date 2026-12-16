# Tasks: close an agent from the phone
Status: not started

- [ ] 1. Add the close route
  - edit: `crates/octo-server/src/web.rs` | read: `web.rs:649-663` (Route), `web.rs:700-806` (parse_head, pane_route), `web.rs:1172-1243` (answer), `web.rs:1071-1100` (spawn_agent), `crates/octo-core/src/engine.rs:992-1010` (close)
  - contract: `Route::Close(PaneId)` from `"close"` in `pane_route`, as a POST route that takes a body; `fn close_pane(engine: &Engine, pane: PaneId) -> Vec<u8>` gives 204 when closed, 200 with the notice text when a worktree was kept, 404 for `NoSuchPane`, 422 for anything else. The gate arms in `answer` mirror `Route::Reply`.
  - tests: a parse test like `parses_the_reply_request` (`web.rs:1522`); a route test modelled on `the_reply_route_stops_a_working_agent` (`web.rs:2417`) covering 204, 403 (read-only device, missing header), and 404 (replies off, unknown pane)
  - done: `cargo test -p octo-server web::`

- [ ] 2. Add the Delete button to the agent view (after: 1)
  - edit: `crates/octo-server/src/web/index.html`, `crates/octo-server/src/web.rs` (test only) | read: `index.html:339-370` (openView/closeView), `index.html:446-472` (Stop and disarm), `index.html:575-600` (post)
  - contract: the button is shown only when `row.canReply`; the first tap arms it for 3 seconds, the second tap sends a POST to `/api/panes/<id>/close` with `X-Octo-Reply: 1`. On 200, show the notice in `row.note`; on 200 or 204, call `closeView()`.
  - test: `PAGE` contains the close path (same idea as `page_closes_the_view_on_back`, `web.rs:2681`)
  - done: `cargo test -p octo-server page_`

- [ ] 3. Verify
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`

## Fresh session
- [ ] 4. Write `docs/decisions/0066-phone-close-agent.md` from `git diff` and `PLAN.md`
  - done: records the behaviour that shipped, the amendments to 0061 and 0063, and any deviations from `PLAN.md`
