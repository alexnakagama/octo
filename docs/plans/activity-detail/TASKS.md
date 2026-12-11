# Tasks: activity detail
Status: not started

- [ ] 1. Add the activity wire types and bump the protocol
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` | read: `messages.rs:85-89` (HookEvent derives), `messages.rs:129-149` (PaneInfo), `messages.rs:239-244` (Hook), `lib.rs:16`
  - contract: `pub enum ActivityKind { Tool, Permission, TurnDone }` and `pub struct Activity { pub kind: ActivityKind, pub text: String }`, with the same derives as `PaneInfo`. Add `PaneInfo.activity: Option<Activity>` as the last field and `ClientMsg::Hook { pane, event, session, activity: Option<Activity> }`. Set `PROTOCOL_VERSION = 10`. Re-export them like `HookEvent`.
  - done: `cargo test -p octo-protocol`

- [ ] 2. Mechanical: make the workspace compile with `activity: None` everywhere
  - edit: the `PaneInfo` literals at `crates/octo-core/src/engine.rs:512`, `crates/octo-server/src/notify.rs:160`, `crates/octo-tui/src/view.rs:760,804,923`, `crates/octo-tui/src/app.rs:1253,1277` and `crates/octo/src/main.rs:744`. The `ClientMsg::Hook` literals at `crates/octo/src/hook.rs:80` and `crates/octo-server/tests/attach.rs:205,247,472`. Bind `activity` in `crates/octo-server/src/connection.rs:142-147`, but ignore it for now.
  - done: `cargo check --workspace --all-targets`

- [ ] 3. Store the activity in the engine; clear it on state change
  - edit: `crates/octo-core/src/engine.rs`, `crates/octo-core/src/pane.rs`, `crates/octo-server/src/connection.rs` | read: `engine.rs:695-716` (hook), `pane.rs:55-61` (refresh), engine hook tests `engine.rs:1217-1253`
  - contract: `Engine::hook(&self, pane: PaneId, event: HookEvent, session: Option<String>, activity: Option<Activity>)`. Order: `on_hook`, then `refresh` (which sets `info.activity = None` on a state change), then cut the text to 80 chars, then set it if it differs and mark `changed`. Connection passes `activity` through. Update the existing `engine.hook(..)` test calls, including the one at `:1443`.
  - tests: `hook_activity_is_published_and_replaced` (a Working+Tool hook, then a Working+None hook, each sends `PaneUpdated`) and `state_change_clears_activity` (Waiting+Permission, then an Idle hook gives `activity == None`)
  - done: `cargo test -p octo-core engine::tests::hook`

- [ ] 4. Build the activity from the hook payload in `octo hook`
  - edit: `crates/octo/src/hook.rs` | read: `hook.rs:22-58`, `hook.rs:64-88`, tests `hook.rs:90-117`
  - contract: `fn activity(event: &str, payload: Option<&str>) -> Option<Activity>` uses the mapping in PLAN.md, normalizing the raw name the way `parse_event` does. `fn clip(s: &str, max: usize) -> String` cuts on a char boundary, adds `…`, and turns newlines into spaces. In `run`, read the payload once and use it for both `session_id` and `activity`.
  - tests: PreToolUse Edit/Bash/other, Notification permission_prompt, Notification with no type and "permission" in the message, idle Notification, Stop, `agent-turn-complete` with no payload, `working` gives None, a multibyte string cut at 80 chars
  - done: `cargo test -p octo hook::`

- [ ] 5. End-to-end: an attached client sees the activity arrive and clear
  - edit: `crates/octo-server/tests/attach.rs` | read: `attach.rs:197-255` (hooks_and_close_update_attached_clients), helper `:471`
  - contract: let the `hook(ctl, pane, event)` helper take `activity`, or add `hook_with`. Test `activity_reaches_attached_clients`.
  - done: `cargo test -p octo-server --test attach activity`

--- session cut: core/server -> notify/tui/cli ---

- [ ] 6. Put the activity in the daemon notification body
  - edit: `crates/octo-server/src/notify.rs` | read: `notify.rs:49-68`, tests `notify.rs:156-200`
  - contract: the body is `"{name}: {text}"` when `info.activity` is `Some`, and stays `"{name} is waiting"` otherwise. The same string goes into `OCTO_NOTIFY_BODY`.
  - done: `cargo test -p octo-server notify::`

- [ ] 7. Sort permission prompts first in the attention order
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:665-676` (overview_order), `app.rs:715-735` (waiting_by_age, focus_next_waiting), tests `app.rs:1590-1640`
  - contract: the sort key in `waiting_by_age` is `(activity.kind != Some(Permission), state_since, id)`
  - tests: `permission_prompts_come_first` checks both `overview_order` and `Ctrl-Space a`
  - done: `cargo test -p octo-tui app::`

- [ ] 8. Show the activity in the tile header and the overview
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:371-395` (draw_pane), `view.rs:683-720` (draw_overview), helpers `:149` state_glyph, `:160` truncate; tests `:830` render, `:864` draws_the_overview
  - contract: the header adds a span after the state label, in the waiting color for Permission and dimmed otherwise, cut to fit the remaining width. An overview row shows `activity.text` in place of the mirror's `last_line` when there is one.
  - tests: `header_shows_activity` and `overview_prefers_activity_over_last_line`
  - done: `cargo test -p octo-tui view::`

- [ ] 9. Add a `DOING` column to `octo ls`
  - edit: `crates/octo/src/main.rs` | read: `main.rs:536-570` (list), tests `main.rs:740-760`
  - contract: pull out `fn ls_row(p: &PaneInfo, workspace: &str, now: u64) -> String` so it can be tested. `DOING` is `{:<30}`, cut, shows `-` when there's no activity, and sits before `COMMAND`. Update the header to match.
  - done: `cargo test -p octo main::tests`

## Fresh session
- [ ] 10. Write `docs/decisions/0016-activity-detail.md` from `git diff` and `PLAN.md`. Update `docs/agents.md` (activity mapping, where it shows up, secrets note) and `docs/architecture.md` (Agent state paragraph and ADR list).
  - done: the docs describe the shipped behavior and any deviations from PLAN.md. The full Verify command from CLAUDE.md passes.
