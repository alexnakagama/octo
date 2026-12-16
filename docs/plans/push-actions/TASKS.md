# Tasks: push action buttons
Status: not started

- [ ] 1. Add the action-token store
  - edit: `crates/octo-server/src/web/actions.rs` (new), `crates/octo-server/src/web.rs:22` (add `pub(crate) mod actions;`) | read: `crates/octo-server/src/web/devices.rs:22-26` (`random_hex`), `crates/octo-server/src/web.rs:727-737` (`token_ok`)
  - contract: `pub(crate) enum Act { Key(u8), Choose { menu: String, n: u8 } }`; `pub(crate) struct Actions`; `Actions::mint(&mut self, pane: PaneId, since: u64, acts: Vec<(String, Act)>, now_ms: u64) -> io::Result<Vec<(String, String)>>` (label, token); `Actions::take(&mut self, token: &str, now_ms: u64) -> Option<(PaneId, u64, Act)>` removes the whole group; `clear(&mut self)`. TTL 30 min, at most 32 groups (oldest dropped), expired groups pruned on every call.
  - done: `cargo test -p octo-server web::actions` (tests: one use consumes siblings, expired → None, cap drops oldest, wrong token → None)

- [ ] 2. Extract the shared answer dispatch from `reply_to`
  - edit: `crates/octo-server/src/web.rs` | read: `crates/octo-server/src/web.rs:878-934`
  - contract: `fn perform(engine: &Engine, pane: PaneId, since: u64, act: &Act) -> Result<(), CoreError>` (`Key` → `answer_prompt`, `Choose` → `choose(pane, menu, Some(n))`); `fn outcome(sent: Result<(), CoreError>) -> Vec<u8>` (the 204/404/409/422 mapping now at 919-933). `reply_to` keeps its behavior.
  - done: `cargo test -p octo-server web::tests::the_reply_route`

- [ ] 3. Add the `POST /api/act/<token>` route and thread the store through
  - edit: `crates/octo-server/src/web.rs`, `crates/octo-server/src/lib.rs:104-119` | read: `crates/octo-server/src/web.rs:585-725` (Route, Req, parse_head, pane_route), `:1002-1053` (answer), `:196-235` (new/set), `:343-396` (accept/serve)
  - contract: `Route::Act(String)`; POST allowed for `Reply | Act`; `Act` accepts no or zero `Content-Length` (any body → 400). `WebControl::new(config, engine, actions: Arc<Mutex<Actions>>)`, passed like `devices` into accept → serve → answer. In `answer`: no cookie needed; `!reply_on` → 404; no `reply_header` → 403; `take` is None → 403; else `outcome(perform(..))`. `set(false)` clears the store.
  - done: `cargo test -p octo-server web::` (new: `parses_the_act_request`, `the_act_route_answers_once` 204 then 403, `the_act_route_needs_reply_on`, `a_stale_act_is_409`)

--- session cut: web -> push/config ---

- [ ] 4. Add the `actions` config switch
  - edit: `crates/octo-server/src/push.rs:21-29` (`pub actions: bool` on `PushConfig`), `crates/octo/src/config.rs:45-50,127-132,332-348` (`Push.actions`, `RawPush.actions` `#[serde(default)]`), `crates/octo/src/main.rs:503` | also fix the constructors at `crates/octo-server/src/push.rs:345-350` and `crates/octo-server/tests/attach.rs:1396,1453`
  - contract: `[push] actions = true|false`, default false; a non-bool is a config error.
  - done: `cargo test -p octo config:: && cargo build`

- [ ] 5. Build the buttons and send the `Actions` header
  - edit: `crates/octo-server/src/push.rs` | read: `crates/octo-server/src/push.rs:31-78,322-360`, `crates/octo-core/src/prompt.rs:81-97`
  - contract: `pub(crate) fn buttons(info: &PaneInfo, menu: Option<&Menu>) -> Vec<(String, Act)>` (menu → first 3 options; else `ActivityKind::Permission` → Allow `Key(b'1')`, Deny `Key(0x1b)`; else empty); `fn label(raw: &str, n: u8) -> String` (printable ASCII minus `,;"'`, trimmed, ≤40, empty → digit). `PushMsg.actions: Vec<(String, String)>` (label, url); `send` adds `Actions` only when non-empty.
  - done: `cargo test -p octo-server push::` (new: `buttons_prefer_the_menu`, `a_permission_prompt_gets_allow_and_deny`, `labels_are_header_safe`, `send_posts_the_actions`, existing `send_posts_the_message` has no `Actions`)

- [ ] 6. Mint tokens in `push_later` and wire the store
  - edit: `crates/octo-server/src/push.rs:135-206`, `crates/octo-server/src/lib.rs:113-119` | read: `crates/octo-core/src/engine.rs:769-777` (`Engine::menu`)
  - contract: `push_when_waiting(engine, cfg, web, actions: Arc<Mutex<Actions>>)`. In `push_later`, when `cfg.actions && status.reply && url.is_some()`: `engine.menu(id)` → `buttons` → `mint(id, info.state_since, ..)` → url `{url}api/act/{token}` (url ends in `/`). A mint error is logged, and the push goes out without buttons.
  - done: `cargo test -p octo-server`

- [ ] 7. Check it by hand on a phone
  - `octo --session pushtest` with `[web] bind="tailscale" reply=true` and `[push] actions=true`. Pair, get a permission prompt, tap Allow in ntfy. Tap it again and expect an error. Also tap a menu option.
  - done: results noted in the ADR's Verification section

## Fresh session
- [ ] 8. Write `docs/decisions/0060-push-actions.md` from `git diff` + `PLAN.md`; amend the status lines of 0058 and 0052; update the `[push]` block and prose in `README.md:255-288` (with the topic-secrecy warning for tokens)
  - done: records shipped behavior, deviations from `PLAN.md`, and Verify passes (`cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`)
