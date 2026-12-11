# Tasks: initial prompt and `octo send`
Status: not started

- [ ] 1. Add `prompt` to `SpawnRequest` and bump the protocol
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` | read: `crates/octo-protocol/src/messages.rs:116-140`, `crates/octo-protocol/src/lib.rs:16`
  - contract: `pub prompt: Option<String>` (doc: "Initial task for the agent; never saved or replayed on restore"), `SpawnRequest::profile` sets `None`; `PROTOCOL_VERSION = 5`
  - done: `cargo test -p octo-protocol`

- [ ] 2. Add `prompt: None` to every other `SpawnRequest` literal (a mechanical change across 4 files)
  - edit: `crates/octo-core/src/engine.rs` (:198, :644, :679, :708, :845, :920), `crates/octo-server/tests/attach.rs` (:46, :274, :310), `crates/octo-tui/src/app.rs:680`, `crates/octo/src/main.rs:131`
  - done: `cargo build --all-targets`

--- session cut: protocol -> core ---

- [ ] 3. Add `PromptMode` to profiles and the config file
  - edit: `crates/octo-core/src/profile.rs`, `crates/octo/src/config.rs` | read: `crates/octo-core/src/profile.rs:26-52`, `crates/octo/src/config.rs:29-100`
  - contract: `pub enum PromptMode { Argument, Typed }` (default `Typed`); `AgentProfile.prompt: PromptMode`; builtins: claude/codex `Argument`, shell `Typed`; `pub fn prompt_args(mode: PromptMode, prompt: &str) -> Vec<String>` → `["--", prompt]` or `[]`. `RawProfile` gets an optional `prompt` key, `"argument"|"typed"`; any other value is rejected.
  - done: `cargo test -p octo-core profile && cargo test -p octo config`

- [ ] 4. Deliver the prompt in `Engine::spawn`
  - edit: `crates/octo-core/src/engine.rs` | read: `crates/octo-core/src/engine.rs:149-215`, `:379-395`, `:570-596`, tests `:692-715`
  - contract: `resolve_command` returns `Resolved { command: Vec<String>, env: Env, typed: Option<Vec<u8>> }`. For a profile command with `Argument`, it appends `prompt_args`. For `Typed`, or any custom `req.command`, it sets `typed = prompt + "\r"`. `spawn` calls `self.write(id, typed)` after `start_pane` returns Ok. `restore` ignores `typed`. An empty prompt counts as `None`.
  - done: `cargo test -p octo-core resolve_command && cargo test -p octo-core prompt`
  - tests: claude argv ends with `--, <prompt>` after the hook args; custom command unchanged plus typed; shell pane running `sh` with typed `echo hi` shows `hi` on screen; the saved pane (`saved()` :176) has no prompt

--- session cut: core -> cli ---

- [ ] 5. Add `octo new -p/--prompt`
  - edit: `crates/octo/src/main.rs` | read: `crates/octo/src/main.rs:44-67`, `:125-139`
  - contract: `New { #[arg(short, long)] prompt: Option<String>, .. }` → `SpawnRequest.prompt`
  - done: `cargo test -p octo`

- [ ] 6. Add `octo send <pane> <text> [--no-enter]`
  - edit: `crates/octo/src/main.rs` | read: `crates/octo/src/main.rs:267-300` (new_pane, list), `crates/octo-client/src/lib.rs:47-140`
  - contract: `fn find_pane(panes: &[PaneInfo], target: &str) -> Result<PaneId>` (numeric target → an existing id; otherwise exactly one name match; errors say "no pane"/"several panes named"). `async fn send(socket: &Path, target: &str, text: &str, enter: bool) -> Result<()>` uses `connect(.., Control)`, sends `request(Input{text})`, sleeps 100 ms, then sends `request(Input{"\r"})`; an `Error` reply → Err.
  - done: `cargo test -p octo find_pane`

- [ ] 7. Integration test, then check by hand
  - edit: `crates/octo-server/tests/attach.rs` | read: `crates/octo-server/tests/attach.rs:40-80` (spawn helper, `control()` :74)
  - contract: test: a Control client spawns `sh` with prompt `echo first`, then sends `Input` `echo second\r`; the attached snapshot/output contains both
  - done: `cargo test -p octo-server --test attach prompt`
  - manual (`--session try`): `octo new claude -p "say hi"`, `octo new codex -p "say hi"`, `octo send claude "and bye"`; then `octo --session try kill-server --forget`. If `--` breaks an agent, adjust `prompt_args`.

## Fresh session
- [ ] 8. Docs: `docs/agents.md` (usage of `-p` and `send`, the `prompt` profile key near "Manual setup" :53), `docs/architecture.md:47` CLI list (add `send`)
  - done: the commands and config key in the docs match `octo --help`
- [ ] 9. Write `docs/decisions/0010-initial-prompt.md` from `git diff` + `PLAN.md`, and link it in the `docs/architecture.md` ADR list
  - done: records the shipped behavior (prompt not restored, PromptMode, 100 ms Enter) and any deviations
- [ ] 10. Run Verify: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
