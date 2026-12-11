# ADR 0009: Config file

Status: Accepted
Date: 2026-12-11

## Context

Agent profiles were built into `octo-core`, the prefix key was fixed to Ctrl-Space,
and the notifier and the agent hooks could only be set through environment
variables. Adding an agent, changing a model flag or moving the prefix meant
editing the source or exporting variables in every shell that might start the
daemon.

## Options considered

### A. Only environment variables and flags
No new file, but profiles (a command plus env) don't fit in a variable, and a
daemon autostarted from another shell would see different values.

### B. A TOML file read by the `octo` binary (chosen)
One file with a typed schema. The libraries receive plain values, so none of them
reads files.

### C. Read the file in each crate that needs it
`octo-tui` would need profile types from `octo-core`, breaking
[ADR 0001](0001-process-architecture.md) and [ADR 0004](0004-workspace-and-protocol.md).

## Decision

**Option B.**

- `$XDG_CONFIG_HOME/octo/config.toml` (fallback `~/.config/octo/config.toml`;
  `paths::config_path`). A relative `XDG_CONFIG_HOME` is ignored. A missing file means
  the defaults.
- `crates/octo/src/config.rs` parses it. Profiles go into `EngineConfig` through
  `ServerConfig.profiles`; the prefix goes into `TuiOptions.prefix`. `octo-tui` and
  `octo-client` still don't depend on `octo-core`.
- Keys: `prefix`, `notify_cmd`, `agent_hooks`, `mouse` (default `true`,
  [ADR 0014](0014-mouse-support.md)) and `[[profile]]` tables with `name`,
  `command` (argv), `hooks` (`"none"` or `"claude"`) and `env`.
- Profiles are added to the built-ins. A profile named like a built-in replaces it in
  place; new names go to the end of the menu. Profile `env` is applied before a
  request's own `env`, so the request wins.
- Environment wins over the file: `OCTO_NOTIFY_CMD` over `notify_cmd`,
  `OCTO_AGENT_HOOKS` over `agent_hooks`.
- An invalid file is an error, not a warning: bad TOML, unknown keys
  (`deny_unknown_fields`), an empty name or command, duplicate names, a bad prefix.
  `octo` prints the path and the problem and exits before it autostarts the daemon
  or opens the TUI. `octo hook` and `octo kill-server` skip the file, so agents and
  shutdown keep working while it is broken.
- The prefix is `C-<char>` or `C-Space`. `C-[`, `C-m`, `C-i` (they look like Esc,
  Enter, Tab), characters with no control code and `C-3` (same byte as Esc) are
  rejected. A double prefix sends the prefix's own bytes.
- The file is read once at startup and never reloaded.
- No protocol change: `Welcome.profiles` stays a list of names and
  `PROTOCOL_VERSION` stays 4 (at the time; it is 9 since
  [ADR 0015](0015-workspaces.md)).

## Consequences

- Gains: agents, flags, env, prefix and notifier live in one place.
- A running daemon keeps the profiles it started with. After editing them, run
  `octo kill-server`; the panes come back at the next start. A new prefix applies at
  the next attach.
- If a saved pane's profile was removed from the file, its restore fails with
  `UnknownProfile`, which the daemon logs. The other panes still come back.
- A broken file blocks most commands until fixed.
- No Alt or multi-key prefixes, and no per-profile worktree default.
- Revisit if: reloading without a restart, or more settings, are needed.
