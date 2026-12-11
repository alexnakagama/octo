# Tasks: config file
Status: not started

- [ ] 1. Add the config path helper
  - edit: `crates/octo-protocol/src/paths.rs` | read: `crates/octo-protocol/src/paths.rs:25-60`
  - contract: `pub fn config_path() -> PathBuf`, plus a testable `fn config_dir(xdg_config: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf`, copied from `state_dir` (35-45). Ignore a non-absolute XDG value. Without a home, fall back to `runtime_dir()`.
  - done: `cargo test -p octo-protocol paths`

- [ ] 2. Let profiles come from outside: env, merge, lookup in a list
  - edit: `crates/octo-core/src/profile.rs` | read: `profile.rs:20-52`, `profile.rs:104-166`
  - contract: `AgentProfile` gains `env: Vec<(String, String)>`. `pub fn merge(base: Vec<AgentProfile>, extra: Vec<AgentProfile>) -> Vec<AgentProfile>`: a profile in `extra` with a known name replaces that entry in place, new names are appended. `resolve(profiles: &[AgentProfile], name: &str) -> Option<AgentProfile>` replaces `resolve(name)`.
  - done: `cargo test -p octo-core profile`

- [ ] 3. Have the engine use the configured profiles and their env (after: 2)
  - edit: `crates/octo-core/src/engine.rs` | read: `engine.rs:27-48`, `engine.rs:120-200`, `engine.rs:285-305`, `engine.rs:553-596`, `engine.rs:625-650`
  - contract: `EngineConfig.profiles: Vec<AgentProfile>`, defaulting to `profile::builtin()`. `Engine::profiles()` (126) lists these. `resolve_command` (555) and `resume_command` (578) take `profiles: &[AgentProfile]`, and `resolve_command` returns the profile's env too. In the env loop (301), profile env goes before `req.env`, so the request wins. Callers at 143 and 195. Tests: a custom profile spawns and appears in `profiles()`; request env overrides profile env.
  - done: `cargo test -p octo-core engine`

- [ ] 4. Pass profiles through the server (after: 3)
  - edit: `crates/octo-server/src/lib.rs` | read: `lib.rs:32-75`
  - contract: `ServerConfig.profiles: Vec<AgentProfile>`, forwarded to `EngineConfig` at 68. Fix every `ServerConfig { .. }` literal, tests included (`grep -rn "ServerConfig {" crates`).
  - done: `cargo test -p octo-server`

--- session cut: core/server -> tui ---

- [ ] 5. Make the prefix key configurable in the TUI
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/lib.rs` | read: `app.rs:15-24`, `app.rs:87-135`, `app.rs:405-415`, `app.rs:515-545`, `view.rs:145-160`, `view.rs:340-355`, `lib.rs:30-45`, `lib.rs:95-105`
  - contract: `pub struct Prefix` (a key code plus modifiers), with `Prefix::parse(&str) -> Result<Prefix, String>` for `C-Space` and `C-<char>` (reject `C-[`, `C-m`, `C-i`), `Default` = Ctrl-Space (still matches `Char('@')`), `fn matches(&self, &KeyEvent) -> bool`, and `Display` (`Ctrl-A`). `is_prefix` becomes `prefix.matches`. A double prefix sends `keys::encode(prefix key)`. `TuiOptions.prefix: Prefix` goes into `App::new`, and the hints at view.rs:153 and 350 and app.rs:527 use `Display`.
  - done: `cargo test -p octo-tui prefix`

--- session cut: tui -> binary ---

- [ ] 6. Load and validate the config file
  - edit: `Cargo.toml` (workspace `toml`), `crates/octo/Cargo.toml`, `crates/octo/src/config.rs` (new) | read: `crates/octo-core/src/manifest.rs:60-90`
  - contract: `pub struct Config { prefix: Prefix, notify_cmd: Option<String>, agent_hooks: Option<bool>, profiles: Vec<AgentProfile> }` and `pub fn load(path: &Path) -> anyhow::Result<Config>`. A missing file gives the defaults. The raw serde structs use `deny_unknown_fields`, with `[[profile]]` and `hooks` = `"none"`/`"claude"`. Errors name the path and cover an empty name or command and duplicate names. Tests parse from strings through `fn parse(&str)`.
  - done: `cargo test -p octo config`

- [ ] 7. Use the config in the CLI, env vars first (after: 6)
  - edit: `crates/octo/src/main.rs` | read: `main.rs:110-140`, `main.rs:160-230`
  - contract: load `config::load(&paths::config_path())` before attach or autostart and in `server()`, and exit on error. Notifier: `Notifier::from_env(env.or(config.notify_cmd))`. Hooks: `hooks_enabled(env)` when the env var is set, otherwise `config.agent_hooks.unwrap_or(true)`. `ServerConfig.profiles = profile::merge(builtin(), config.profiles)`. `TuiOptions.prefix = config.prefix`. Test the precedence with a pure helper.
  - done: `cargo test -p octo && cargo run -p octo -- --session cfgtest ls` with a broken config at `XDG_CONFIG_HOME=/tmp/claude-…/x` prints the error. Then `octo --session cfgtest kill-server`.

## Fresh session
- [ ] 8. Write `docs/decisions/0009-config-file.md` from `git diff` and `PLAN.md`. Add a Configuration section to `docs/agents.md` (example file, precedence, the restart needed). In `docs/architecture.md`, drop the "TOML config is planned" and "Prefix key is fixed" known limits and add the path to the Processes list.
  - done: the docs match what shipped, and `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` passes.
