Status: done 2026-12-11
# Automatic agent hooks
**Goal:** octo adds Claude Code's state hooks to every `claude` pane it launches, so panes report their exact state without the user editing `~/.claude/settings.json`.
**ADR:** builds on `docs/decisions/0003-agent-state.md` (hooks > heuristics)

## Decisions
- Inject with `claude --settings '<json>'`. Claude merges hooks from every settings source, so the user's own hooks keep working. Editing the global file was rejected because octo shouldn't write user config.
- Claude only. Codex's `-c notify=…` would replace the user's own `notify`, so Codex keeps the manual setup.
- Events: `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Notification`, `Stop`. `PostToolUse` flips the pane back to working after the user approves a permission prompt, because `PreToolUse` fired before the prompt.
- Hook commands call the daemon's own executable (`current_exe`), shell-quoted, not `octo` from PATH. That way a `cargo run` build talks to its own daemon.
- On/off is `EngineConfig.agent_hooks: Option<PathBuf>`, the octo executable. `None` turns it off, and is the default, so tests don't change.
- Opt-out: `OCTO_AGENT_HOOKS=off|0|false`, read by `octo server` at startup. No protocol change, so `PROTOCOL_VERSION` stays the same.
- Only panes started from the profile get hooks. A custom `octo new -- claude …` command is left alone.
- JSON is built by hand with a small escape function. octo-core has no `serde_json` dependency, and this doesn't justify adding one.

## Assumptions
- ⚠ `claude --settings` accepts an inline JSON string (not only a file path), and the hooks format is `{"hooks":{"<Event>":[{"hooks":[{"type":"command","command":"…"}]}]}}`. Check against the current Claude Code docs or `claude --help` before task 1. If it only takes a path, write the JSON to `<runtime dir>/octo/hooks-claude.json` instead.
- Duplicate events (user hooks + injected hooks) are harmless: `AgentTracker::on_hook` just sets the state.
- The daemon inherits its env from whichever client started it, so the opt-out only takes effect when the daemon starts.

## Touches
- `crates/octo-core/src/profile.rs` (modify)
- `crates/octo-core/src/engine.rs` (modify)
- `crates/octo-server/src/lib.rs`, `crates/octo-server/tests/attach.rs` (modify)
- `crates/octo/src/main.rs` (modify)
- `docs/agents.md`, `docs/architecture.md` (modify)

## Risks
- Settings with `disableAllHooks` or managed `allowManagedHooksOnly` drop the injected hooks. The pane silently falls back to heuristics, which is acceptable, but the docs should say so.
- A path with `'` or `"` must survive both shell and JSON quoting. This is covered by a unit test.
- Once any hook arrives, hooks override heuristics for the rest of the pane's life. A Claude version that stops firing `Stop` would leave the pane stuck on "working".
