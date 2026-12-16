# Tasks: start an agent from the phone
Status: not started

- [ ] 1. Add the `[web] spawn` config key
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `crates/octo-server/src/web.rs`
  - read: `config.rs:60-76` (Web + default), `config.rs:140-147` (RawWeb), `config.rs:366-370` (mapping), `config.rs:425-445` (test), `main.rs:512-521`, `web.rs:118-131` (WebConfig)
  - contract: `Web.spawn: bool` (default false), `RawWeb.spawn: Option<bool>`, `WebConfig.spawn: bool`
  - done: `cargo test -p octo config`

- [ ] 2. Replace `reply_on: bool` with `Gates`
  - edit: `crates/octo-server/src/web.rs`
  - read: `web.rs:296-340` (start), `web.rs:354-430` (accept/serve), `web.rs:1046-1125` (answer/act), `web.rs:1785-1800` (test `ask`)
  - contract: `#[derive(Clone, Copy)] struct Gates { reply: bool, spawn: bool }`, built in start as `spawn: config.reply && config.spawn`; the test `ask(head, body, reply_on: bool)` keeps its signature (spawn false), and a new `ask_gates(head, body, Gates)` is added
  - done: `cargo test -p octo-server web::`

- [ ] 3. Advertise spawn in the status
  - edit: `crates/octo-server/src/web.rs`
  - read: `web.rs:768-784` (status_json), `web.rs:480` (events), `web.rs:1086-1090`, `octo-core/src/engine.rs:210-213` (profiles)
  - contract: `status_json(engine, reply: bool, spawn: bool, now_ms)`; adds `"spawn"`, and `"profiles"` = `engine.profiles()` minus `"shell"`, or `[]` when spawn is off. The callers pass the gate AND `device_reply`
  - test: `status_offers_spawn_only_when_on`
  - done: `cargo test -p octo-server web::tests::status_`

- [ ] 4. Parse `POST /api/spawn`
  - edit: `crates/octo-server/src/web.rs`
  - read: `web.rs:599-612` (Route), `web.rs:664-676` (path table + method rule), `web.rs:714-722` (body_len)
  - contract: `Route::Spawn`, POST only (GET is 405), Content-Length required and ≤ `MAX_BODY`, like `Route::Reply`
  - test: `parses_the_spawn_request`
  - done: `cargo test -p octo-server web::tests::parses_`

- [ ] 5. Handle the spawn route
  - edit: `crates/octo-server/src/web.rs`
  - read: `web.rs:900-966` (ReplyBody, reply_to, outcome), `web.rs:1094-1098` (reply gating), `octo-core/src/engine.rs:115-130` (CoreError), `octo-core/src/engine.rs:335-347,377-420` (spawn/resolve_workspace), `octo-protocol/src/messages.rs:407-436`
  - contract: `fn spawn_agent(engine: &Engine, body: &[u8]) -> Vec<u8>`; `SpawnBody { workspace: u32, profile: String, prompt: String, name: Option<String> }`; the request is `SpawnRequest { workspace: Some(WorkspaceId(w)), prompt: Some(trimmed), name: non-blank, worktree: false, ..SpawnRequest::profile(p) }`. Gating: `!gates.spawn` → 404, `!device_reply || !reply_header` → 403. Answers: 200 `{"pane":id}`; 400 for bad JSON, a blank prompt, `shell`, or `UnknownProfile`; 404 for `NoSuchWorkspace`; 500 for anything else
  - tests: `the_spawn_route_starts_an_agent_with_its_prompt` (a Rig with an `EngineConfig` profile `test` running `sh`; check the pane exists with its name and workspace), `the_spawn_route_is_gated` (off → 404, read-only device or no header → 403, shell → 400, unknown workspace → 404)
  - done: `cargo test -p octo-server web::tests::the_spawn_route`

--- session cut: server -> page ---

- [ ] 6. Add the new-agent sheet to the page
  - edit: `crates/octo-server/src/web/index.html`
  - read: `index.html:111-131` (reply CSS), `index.html:283-323` (addReply), `index.html:382-415` (post helper), `index.html:531-590` (render/poll), the `#pane=` hash handling
  - contract: a "+ New agent" button shown only when `status.spawn`; a form with workspace `<select>` (status.workspaces), profile `<select>` (status.profiles), optional name, prompt textarea, and Start. POST `/api/spawn` with `X-Octo-Reply: 1` and a 5 s abort; on 200 it opens and scrolls to the new pane's row once it shows up; errors are shown inline by status code. `textContent` only, no innerHTML
  - done: `cargo test -p octo-server web::tests::page_` (the markup test still passes), then by hand: `cargo run -p octo -- --session phone-spawn`, set `[web] reply = true, spawn = true, bind = "tailscale"`, pair and start an agent, then `octo --session phone-spawn kill-server`

## Fresh session
- [ ] 7. Docs and ADR
  - edit: `README.md:255-261,337-340` (`[web] spawn`), `docs/agents.md:565` (example block), new `docs/decisions/0062-phone-spawn.md`, "Extended by 0062" in the status lines of `0051-phone-view.md` and `0052-phone-reply.md`
  - done: the ADR records the shipped behavior from `git diff` and any deviations from `PLAN.md`; run Verify (`cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`)
