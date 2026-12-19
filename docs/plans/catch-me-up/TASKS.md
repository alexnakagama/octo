# Tasks: catch me up
Status: not started

- [ ] 1. Add the wire types
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs`, `crates/octo-protocol/src/frame.rs` | read: `crates/octo-protocol/src/messages.rs:228-235,645-652,853-860`, `crates/octo-protocol/src/frame.rs:104-130`
  - contract: `struct CatchUp { prompt: Option<String>, message: Option<String>, commands: u32, files: Vec<String>, total_files: u32 }`; `ClientMsg::CatchUp { pane: PaneId }`; `ServerMsg::CatchUp { pane: PaneId, catch_up: CatchUp }`; `PROTOCOL_VERSION = 33`
  - done: `cargo test -p octo-protocol`
- [ ] 2. Parse both transcripts, with fixtures
  - edit: `crates/octo-core/src/catch_up.rs` (new), `crates/octo-core/src/lib.rs`, `crates/octo-core/tests/fixtures/catch_up/{claude,codex}.jsonl` (new, invented text) | read: `crates/octo-core/src/usage.rs:58-85,178-240`, `PLAN.md` parsing rules
  - contract: `pub(crate) fn read(path: &Path) -> io::Result<CatchUp>` — regular files only, last 16 MiB, drop a cut first line; prompt ≤500 chars, message ≤4000, files deduplicated, newest first, ≤8 plus the total
  - done: `cargo test -p octo-core catch_up` (reset on new prompt, meta/sidechain/tool_result skipped, slash command, cut first line, bad JSON, Codex)
- [ ] 3. Keep the path per pane and expose the engine call (after: 2)
  - edit: `crates/octo-core/src/pane.rs`, `crates/octo-core/src/engine.rs` | read: `crates/octo-core/src/pane.rs:42-82,427-447`, `crates/octo-core/src/engine.rs:193-223,894-922,1531-1540,1564-1590,1693-1702,3453-3475`
  - contract: `PaneState.transcript: Option<PathBuf>`, set in `Engine::transcript` before its exited check, cleared on a new session; `pub fn catch_up(&self, pane: PaneId) -> Result<CatchUp, CoreError>` reads without the pane lock and makes files relative with `touch::relative`; new `CoreError::NoConversation`, "no conversation to catch up on yet"
  - done: `cargo test -p octo-core catch_up` (also works after exit; cleared by a new session)

--- session cut: octo-core -> octo-server ---

- [ ] 4. Answer the request off the connection
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` | read: `crates/octo-server/src/connection.rs:358-425`, `crates/octo-server/tests/attach.rs:337-380`
  - contract: `ClientMsg::CatchUp` in `waits_on_network` and `ask_github`, and in the `OFF_CONNECTION` arm of `handle`; a pane with no transcript → `ServerMsg::Error`
  - done: `cargo test -p octo-server catch_up`

--- session cut: octo-server -> octo-tui ---

- [ ] 5. Word the summary
  - edit: `crates/octo-tui/src/catch_up.rs` (new), `crates/octo-tui/src/lib.rs` | read: `crates/octo-tui/src/away.rs:21-110`, `crates/octo-tui/src/review.rs:629-655`, `crates/octo-tui/src/view.rs:2226-2235`
  - contract: `pub struct Section { title: &'static str, text: String }`; `pub fn sections(c: &CatchUp, info: &PaneInfo) -> Vec<Section>` — "You asked", "It did" (`3 commands · 2 files: a.rs, b.rs`), "It said", "Needs now" (permission text, "your reply", "nothing, still working", "nothing, idle" or the exit code); empty parts left out, except a missing prompt: "no prompt found"
  - done: `cargo test -p octo-tui catch_up`
- [ ] 6. Add the command, mode and dialog (after: 5)
  - edit: `crates/octo-tui/src/commands.rs`, `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/status.rs`, `crates/octo-tui/src/help.rs` (one exhaustive `match` change, so together) | read: `crates/octo-tui/src/app.rs:1639-1690,1840-1850,3022-3030,3935-3942`, `crates/octo-tui/src/view.rs:687-689,838-860,2445-2492`, `crates/octo-tui/src/status.rs:98,432-435,870-885`, `crates/octo-tui/src/help.rs:14-70`
  - contract: `Command::CatchUp`, key `b`, title "Catch me up", in "Agents" after `Files`; sends `ClientMsg::CatchUp`; the reply opens `Mode::CatchUp` only if still `Normal` with that pane focused, held in `App.catch_up: Option<CatchUpView { pane, data, scroll }>`; keys and wheel scroll as in `PrPreview`; `Esc`/`q`/`Enter` close; closes if the pane is removed; badge `CATCH UP`
  - done: `cargo test -p octo-tui` (request sent, reply ignored after moving on, scroll bounds, escapes not drawn, small screen)

## Fresh session
- [ ] 7. Write `docs/decisions/0083-catch-me-up.md` from `git diff` + `PLAN.md`; update `README.md` (Features, Keys), `docs/architecture.md` (ADR list, off-connection list near line 215, known limits)
  - done: records shipped behavior and deviations from `PLAN.md`; `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
