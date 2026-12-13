# Tasks: Codex support (tier 1)
Status: not started

- [ ] 1. Capture real Codex formats (no code change)
  - run: install Codex CLI; `codex -c 'notify=["sh","-c","printf %s \"$1\" > /tmp/claude-1000/notify.json","x"]'`, finish one turn
  - check: payload keys (`type`, `thread-id`), `codex --help` shows `-c` at root, `codex resume <thread-id>` works, `codex -c k=v resume <id>` parses
  - done: findings noted under PLAN.md Assumptions (fix ⚠ items or adjust tasks 2–4)

- [ ] 2. Add `AgentHooks::Codex` with hook and resume args
  - edit: `crates/octo-core/src/profile.rs` | read: `profile.rs:19-23,66-77,95-121,185-230`
  - contract: `hook_args(Codex, octo)` → `["-c", "notify=[\"<octo>\",\"hook\",\"agent-turn-complete\"]"]` (path TOML-escaped; `json_str` escaping is valid TOML basic string); `resume_args(Codex, id)` → `["resume", id]`; `builtin()` codex uses `Codex`
  - contract: `pub fn picks_own_session(hooks: AgentHooks, command: &[String]) -> bool` — Claude: `--resume -r --continue -c`; Codex: `resume` arg or `--last`; None: false
  - tests: rename `profile_only_claude_can_resume`; path-quoting test like `profile_hook_path_survives_shell_and_json_quoting` for Codex
  - done: `cargo test -p octo-core profile`

- [ ] 3. Use per-profile session check in restore (after: 2)
  - edit: `crates/octo-core/src/engine.rs` | read: `engine.rs:495-501,1378-1398,1600-1650,3011-3060`
  - contract: `resume_command` calls `profile::picks_own_session(profile.hooks, command)` instead of the inline `matches!`
  - tests: `resolve_command` adds `-c notify=…` to the codex profile, before the `-- <prompt>`; custom `codex -c model=x` is still resumed
  - done: `cargo test -p octo-core resolve_command restore`

--- session cut: octo-core -> octo binary ---

- [ ] 4. Read the Codex `notify` payload in `octo hook`
  - edit: `crates/octo/src/hook.rs`, `crates/octo/src/main.rs` | read: `hook.rs:40-46,255-300`, `main.rs:137-145,266-269`
  - contract: `pub async fn run(raw_event: &str, args: &[String])`; payload = last arg if it parses as a JSON object, else `read_payload()` (don't wait on stdin when the arg is used); `session_id` takes `session_id` or `thread-id`
  - tests: `session_id` on a captured Codex payload (from task 1); `parse_event("agent-turn-complete")` → Waiting (exists, keep)
  - done: `cargo test -p octo hook`

- [ ] 5. Allow `hooks = "codex"` in config
  - edit: `crates/octo/src/config.rs` | read: `config.rs:86-118,225-235,384-392`
  - contract: `RawHooks::Codex` → `AgentHooks::Codex`; error test at :390 switches to another bad value (e.g. `"gemini"`)
  - done: `cargo test -p octo config`

- [ ] 6. Manual end-to-end check
  - run: `cargo run -p octo -- --session codex-test`, start a `codex` pane, finish a turn → state Waiting; `octo --session codex-test kill-server`, reattach → conversation resumed; `octo --session codex-test kill-server --forget`
  - done: both behaviours observed; Verify passes (`cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`)

## Fresh session
- [ ] 7. Docs and ADR
  - edit: `docs/agents.md:201-209` (Codex section: automatic hook, resume, `notify` override note, manual setup for custom commands; drop the TODO(verify)), `docs/agents.md:118-133` (resume mentions Codex), `docs/architecture.md` (link 0047)
  - new: `docs/decisions/0047-codex-support.md` from `git diff` + PLAN.md
  - done: records shipped behaviour and deviations from PLAN.md
