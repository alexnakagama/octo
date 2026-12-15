# Tasks: phone menu choice
Status: not started

- [ ] 1. Add the menu detector and its fixtures
  - edit: `crates/octo-core/src/prompt.rs`, `crates/octo-core/tests/fixtures/claude/{question,plan,permission,output_list}.txt` (new) | read: `crates/octo-core/src/prompt.rs:37-73`, `crates/octo-core/tests/fixtures/codex/exec.txt`
  - contract: `pub struct MenuOption { pub n: u8, pub label: String }`, `pub struct Menu { pub id: String, pub selected: usize, pub options: Vec<MenuOption> }`, `pub fn menu(screen: &str) -> Option<Menu>`. Rows `^[❯›>]?\s*(\d+)\.\s+(.+)` numbered 1..k with no gaps, k≥2; exactly one row has the marker; indented non-numbered rows go with the option above (the label is its first row only); block in the bottom 12 rows, with only blank rows or a footer under it; `None` on checkbox rows. Strip a trailing `(y)`/`(esc)` hint from labels. `id` = 16 hex chars of sha2 over the labels joined by `\n` (sha2 is already a dep).
  - tests: each claude fixture and `codex/exec.txt` → its labels and `selected`; `codex/answered.txt` and `output_list.txt` → `None`; the same menu with the cursor moved → same `id`.
  - done: `cargo test -p octo-core prompt::`

- [ ] 2. `Engine::menu` and `Engine::choose`
  - edit: `crates/octo-core/src/engine.rs`, `crates/octo-core/src/lib.rs` | read: `crates/octo-core/src/engine.rs:352-364`, `:743-790`, `:2301-2312`, `:2490-2546`
  - contract: `pub fn menu(&self, pane: PaneId) -> Option<Menu>`: `None` unless the state is `Waiting`. `pub fn choose(&self, pane: PaneId, menu: &str, n: Option<u8>) -> Result<(), CoreError>`: under one lock it re-detects the menu; no menu or another id → `Stale`; `n` not an option → `Queue("no such option")`; `n > 9` → `Queue("option out of reach")`; sends `b'0'+n` or Esc (for `None`), then `after_input(st)`. lib.rs: `pub use prompt::{Menu, MenuOption};`
  - tests (engine tests, a scripted pane printing a menu via `sh("printf …; cat")`): choose sends the digit (read with `cat -v` like `prompt_reader`); a wrong id → Stale and nothing is sent; a busy pane → `menu` is None.
  - done: `cargo test -p octo-core engine::tests::choose`

--- session cut: core -> server ---

- [ ] 3. Expose the menu in `/api/status` and take choices on the reply route
  - edit: `crates/octo-server/src/web.rs` | read: `web.rs:628-675` (status/pane json), `:747-796` (`Answer`, `reply_to`), `:1369-1420` (Rig), `:1506-` (`the_reply_route_checks_before_it_types`)
  - contract: `status_json` adds per pane `"menu": {"id","selected","options":[{"n","label"}]}` or `null` (via `engine.menu(id)`; `pane_json` keeps its signature, the menu is passed in). `Answer` gains `menu: Option<String>`, `choose: Option<u8>`, `cancel: Option<bool>`. Exactly one of `text` / `key` / `menu`; `menu` needs exactly one of `choose` or `cancel:true`, otherwise 400. Errors map as today: Stale→409, Queue→422. `since` stays required for every form.
  - tests: parse cases (400s); status shows the menu of a scripted pane; choose → 204 and the digit reaches the pane; a stale id → 409; a read-only device → 403 (as in `read_only_devices_cannot_reply`).
  - done: `cargo test -p octo-server web::`

- [ ] 4. Page: option buttons
  - edit: `crates/octo-server/src/web/index.html` | read: `index.html:111-130` (css), `:276-311` (`addReply`, `showReply`), `:313-` (`post`), `:411-442` (`fillRow`)
  - contract: `row.menu = pane.state==="waiting" ? pane.menu : null`. `addReply` adds `row.options` (a vertical list) and a Cancel button. `showReply`: menu → options + Cancel, text box and keys hidden; otherwise the current behavior. Rebuild the buttons only when `menu.id` changes (keeps focus/disabled state across polls); mark `selected` with a class. Tap → `post(id,row,{menu:menu.id, choose:n})`; Cancel → `{menu:menu.id, cancel:true}`. A label matching `/^(type something|other)\b/i` → after a 204, show the text box. Labels via `textContent` only; push the buttons into `row.buttons` so `setSending` disables them. 409 → the existing "moved on" note.
  - done: `cargo test -p octo-server web::tests::page_never_parses_text_as_markup`, plus a headless render with a stubbed status (as in ADR 0056)

- [ ] 5. Try it for real
  - Run `cargo run -p octo -- --session menu server`. In Claude Code, trigger a question, a plan approval and a permission prompt; `octo --session menu capture <pane>` each screen into the task 1 fixtures (replacing the guessed ones), rerun task 1/2 tests, and tap through from a phone. Then `octo --session menu kill-server`.
  - done: the fixtures are real captures; the ⚠ assumptions in PLAN.md are confirmed or fixed

## Fresh session
- [ ] 6. Write `docs/decisions/0057-phone-menu-choice.md` (amends 0052) from `git diff` + `PLAN.md`; update `docs/agents.md` (phone section) and the "Amended by" lines of 0051/0052
  - done: records the shipped behavior, the queue-into-menu gap and the multi-select limit; Verify passes (`cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`)
