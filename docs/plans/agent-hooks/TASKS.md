# Tasks: automatic agent hooks
Status: not started

- [ ] 1. Add hook injection to profiles
  - edit: `crates/octo-core/src/profile.rs` | read: `crates/octo-core/src/profile.rs:1-31`
  - contract: `pub enum AgentHooks { None, Claude }` (derive Debug, Clone, Copy, PartialEq, Eq); new field `AgentProfile.hooks: AgentHooks`; `claude` → `Claude`, others → `None`
  - contract: `pub fn hook_args(hooks: AgentHooks, octo: &Path) -> Vec<String>`: `None` → empty; `Claude` → `["--settings", <json>]` with the 6 events from PLAN.md, each running `<shell-quoted octo> hook <Event>`
  - contract: private `fn shell_quote(&str) -> String` (single quotes, `'` → `'\''`) and `fn json_str(&str) -> String` (escapes `"` `\` and control chars)
  - tests: `None` gives no args; the JSON has all 6 event names; a path containing `'`, `"` and a space round-trips correctly
  - done: `cargo test -p octo-core profile`

- [ ] 2. Append hook args when spawning from a profile (after: 1)
  - edit: `crates/octo-core/src/engine.rs` | read: `crates/octo-core/src/engine.rs:21-40`, `:133-166`
  - contract: `EngineConfig.agent_hooks: Option<PathBuf>`, doc "octo executable used by injected agent hooks; None disables them"; `Default` → `None`
  - contract: pull command resolution out of `spawn` into `fn resolve_command(req: &SpawnRequest, agent_hooks: Option<&Path>) -> Result<Vec<String>, CoreError>`. A non-empty `req.command` passes through unchanged; a profile command gets `profile::hook_args(p.hooks, octo)` appended when `agent_hooks` is `Some`
  - tests (in `mod tests`, line 447): claude profile + `Some` → ends with `--settings`, json; claude profile + `None` → `["claude"]`; custom command + `Some` → unchanged
  - done: `cargo test -p octo-core resolve_command`

--- session cut: core -> server/cli ---

- [ ] 3. Enable hooks in the daemon with the env opt-out (after: 2)
  - edit: `crates/octo-server/src/lib.rs`, `crates/octo-server/tests/attach.rs`, `crates/octo/src/main.rs` | read: `crates/octo-server/src/lib.rs:24-26`, `:47-55`; `crates/octo/src/main.rs:140-150`, `:190-198`
  - contract: `ServerConfig.agent_hooks: Option<PathBuf>`, passed to `EngineConfig`; `attach.rs:19` sets `None`
  - contract: in `main.rs`, `fn agent_hooks_exe() -> Option<PathBuf>`: `None` if `OCTO_AGENT_HOOKS` is `off`/`0`/`false` (any case), otherwise `std::env::current_exe().ok()`; unit-test the env-value parsing as a pure `fn hooks_enabled(value: Option<&str>) -> bool`
  - done: `cargo test -p octo hooks_enabled && cargo test -p octo-server --test attach`

- [ ] 4. Check it by hand with a real `claude`
  - `cargo build`, then `target/debug/octo --session hooks-test`; open a claude pane. Watch idle → working (send a prompt) → waiting (permission prompt) → working (approve) → waiting (Stop). Check the daemon log (`$XDG_RUNTIME_DIR/octo/hooks-test.log`) for hook errors. Repeat with `OCTO_AGENT_HOOKS=off` (heuristics only). Finish with `target/debug/octo --session hooks-test kill-server`
  - done: every transition is seen; run Verify from CLAUDE.md

## Fresh session
- [ ] 5. Update the docs from `git diff` + `PLAN.md`
  - edit: `docs/agents.md` (Claude section: automatic, how to opt out, when manual hooks are still needed: custom commands, `disableAllHooks`); `docs/architecture.md` (Agent state paragraph); drop the `TODO(verify)` for Claude if task 4 confirmed it
  - done: the docs describe the shipped behaviour; `cargo fmt --check` passes
