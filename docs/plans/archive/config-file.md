Status: done 2026-12-11

# Config file
**Goal:** one TOML file, `$XDG_CONFIG_HOME/octo/config.toml` (fallback `~/.config/octo/config.toml`), sets the agent profiles, the prefix key, the notifier and the agent-hooks toggle.   **ADR:** to write: `docs/decisions/0009-config-file.md`

## Decisions
- Format and location: TOML, XDG config dir. If the file is missing, octo uses today's defaults.
- Parse the file in the `octo` binary (`crates/octo/src/config.rs`). Libraries get typed values: profiles go into `EngineConfig` through `ServerConfig`, the prefix goes into `TuiOptions`. This keeps `octo-tui` free of `octo-core` and keeps file I/O out of the libraries.
- Profiles from the file are added to the built-ins. A profile with a built-in's name replaces it in place; new names go to the end of the menu.
- A profile holds `name`, `command` (argv), `hooks = "none"|"claude"` and `env` (a table). Profile env is applied before `SpawnRequest.env`, so the request wins.
- Env vars win over the file: `OCTO_NOTIFY_CMD` over `notify_cmd`, `OCTO_AGENT_HOOKS` over `agent_hooks`.
- An invalid file is an error (bad TOML, unknown keys through `deny_unknown_fields`, an empty command or name, duplicate names, a bad prefix). `octo` exits with the path and the error before it autostarts the daemon or opens the TUI. `octo server` does the same.
- No protocol change: `Welcome.profiles` stays `Vec<String>` and `PROTOCOL_VERSION` stays 4. A per-profile worktree default is left out.
- The file is read once at startup and never reloaded. A daemon picks up profile changes after `kill-server`, a client picks up a new prefix when it attaches.

## Example
```toml
prefix = "C-a"            # C-<char> or C-Space
notify_cmd = "notify-send"  # same values as OCTO_NOTIFY_CMD
agent_hooks = true
[[profile]]
name = "claude"           # replaces the built-in
command = ["claude", "--model", "opus"]
hooks = "claude"
env = { FOO = "bar" }
```

## Assumptions
- ⚠ The prefix is limited to `C-<char>` and `C-Space`. Alt or multi-key prefixes are out of scope, and `C-[`, `C-m` and `C-i` are rejected because they look like Esc, Enter and Tab.
- If a saved pane's profile has been removed from the file, `restore` fails with `UnknownProfile` and the daemon logs it. The other panes still come back.

## Touches
- `Cargo.toml`, `crates/octo/Cargo.toml` (add `toml`), `crates/octo/src/config.rs` (new), `crates/octo/src/main.rs`
- `crates/octo-protocol/src/paths.rs`
- `crates/octo-core/src/profile.rs`, `crates/octo-core/src/engine.rs`
- `crates/octo-server/src/lib.rs`
- `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/lib.rs`

## Risks
- A double prefix has to send the prefix's own bytes (`keys::encode`) instead of the hardcoded Ctrl-Space NUL.
- A daemon that was autostarted before the config changed keeps its old profiles. The docs must say so.
