# Tasks: token usage and context
Status: not started

- [ ] 1. Add protocol types and bump the version
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs:17` | read: `messages.rs:307-315` (TodoProgress style), `messages.rs:351-380`, `messages.rs:493-505`
  - contract: `pub struct TokenUsage { pub context: u64, pub window: Option<u64>, pub input: u64, pub output: u64 }`, where `input` is uncached; `PaneInfo.usage: Option<TokenUsage>`; `ClientMsg::Hook.transcript: Option<String>`; `PROTOCOL_VERSION = 24`
  - then fix every `PaneInfo {` / `ClientMsg::Hook {` literal: `grep -rln "PaneInfo {\|ClientMsg::Hook {" crates`
  - done: `cargo build --all-targets`

--- session cut: protocol -> core ---

- [ ] 2. Write the transcript line parsers with fixtures
  - edit: `crates/octo-core/src/usage.rs` (new), `crates/octo-core/src/lib.rs`, `crates/octo-core/tests/fixtures/usage/{claude.jsonl,codex.jsonl}` (new)
  - contract: `enum Line { Claude { id: String, input: u64, cache_read: u64, cache_create: u64, output: u64 }, Codex(TokenUsage) }`; `fn parse_line(s: &str) -> Option<Line>`. Skip user, summary and null-`info` lines; Codex input = `input_tokens - cached_input_tokens`
  - done: `cargo test -p octo-core usage::`
- [ ] 3. Build the incremental `UsageReader`
  - edit: `crates/octo-core/src/usage.rs`
  - contract: `pub struct UsageReader { path, offset, seen: HashSet<String>, totals, last }`; `fn poll(&mut self, path: &Path) -> io::Result<Option<TokenUsage>>`. Read at most 8 MiB per call and stop at the last `\n`; reset when the path changes or the file shrinks; set the Claude window to 200k, or 1M once context > 200k; return `None` when nothing changed
  - done: `cargo test -p octo-core usage::` (half line, duplicate ids, truncation, Codex last-wins)
- [ ] 4. Wire usage into the engine (after: 3)
  - edit: `crates/octo-core/src/engine.rs`, `crates/octo-core/src/pane.rs` | read: `engine.rs:1373-1410`, `engine.rs:1469-1482`, `pane.rs:59`, `pane.rs:376-378`, `pane.rs:399`
  - contract: `pub fn transcript(&self, pane: PaneId, path: &Path) -> Result<(), CoreError>`. Poll the reader from `Engine`'s `Mutex<HashMap<PaneId, UsageReader>>` without the pane lock held; then, under the pane lock, set `info.usage` and publish only if it changed. Clear `info.usage` and drop the reader in `hook` on a session change (next to `engine.rs:1386-1389`) and on pane exit/close
  - done: `cargo test -p octo-core transcript_` (publishes once per change; session change clears)

--- session cut: core -> hook/server ---

- [ ] 5. Forward `transcript_path` from `octo hook`
  - edit: `crates/octo/src/hook.rs` | read: `hook.rs:43-76`, `hook.rs:369-400`, tests near `hook.rs:775`
  - contract: `fn transcript(payload: &str) -> Option<String>`; `None` when `from_codex_subagent(payload)` is true or the field is empty; set it in `message()`
  - done: `cargo test -p octo transcript`
- [ ] 6. Dispatch the transcript in the server
  - edit: `crates/octo-server/src/connection.rs:175-187`, `crates/octo-server/tests/attach.rs`
  - contract: after `hook` and before `todo`, call `transcript.map_or(Ok(()), |p| engine.transcript(pane, Path::new(&p)))`. A read error is logged and ignored, never returned to the hook
  - done: `cargo test -p octo-server --test attach usage` (write a temp jsonl, send Hook, assert `PaneUpdated` has `usage`)

--- session cut: server -> tui ---

- [ ] 7. Add usage formatting widgets
  - edit: `crates/octo-tui/src/usage.rs` (new), `crates/octo-tui/src/lib.rs` | read: `crates/octo-tui/src/todo.rs:15-80`
  - contract: `pub fn tokens(n: u64) -> String` (`950`, `12k`, `1.2M`); `pub fn compact(u: &TokenUsage, room: usize, theme: &Theme) -> Vec<Span<'static>>`, returning `62% · 120k`, then `62%`, then nothing as room shrinks; color the percentage ≥80% warn and ≥95% error; with no window, show tokens only
  - done: `cargo test -p octo-tui usage::`
- [ ] 8. Show usage in the sidebar
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1289-1342`, `view.rs:1408-1432`
  - contract: `sidebar_line2` puts `usage::compact` right-aligned after the todo compact, sharing the room; todos win when space is short; render nothing when `info.usage` is `None`
  - done: `cargo test -p octo-tui sidebar_`; then manually: `cargo run -p octo -- --session tok` and check that a Claude agent shows `%` after one tool call

## Fresh session
- [ ] 9. Write `docs/decisions/0067-token-usage.md` from `git diff` + `PLAN.md`; add a line to `docs/agents.md` saying usage comes from transcripts
  - done: records shipped behavior and deviations from `PLAN.md`; `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
