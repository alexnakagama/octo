# Codex support (tier 1: state and resume)
**Goal:** `codex` panes report turn ends through `octo hook` without user setup, and
take up their conversation after a daemon restart, as `claude` panes do.
**ADR:** extends [0003](../../decisions/0003-agent-state.md), [0008](../../decisions/0008-session-restore.md); new 0047.

## Decisions
- New `AgentHooks::Codex`; the built-in `codex` profile uses it. Reuses the existing
  `hook_args`/`resume_args` dispatch: no protocol change, no `PROTOCOL_VERSION` bump.
- Hook injected as `-c 'notify=["<octo>","hook","agent-turn-complete"]'` (TOML array
  value), the Codex analogue of Claude's `--settings`. Off with `OCTO_AGENT_HOOKS`.
- `octo hook` reads its payload from the last trailing argument when that parses as
  JSON (Codex `notify`), else from stdin (Claude). Session id: `session_id` or `thread-id`.
- Resume: `resume <id>` appended after the hook args (`codex -c … resume <id>`).
- "Custom command already picks a session" check moves into `profile.rs`, per hooks kind:
  `-c` means `--continue` for Claude but a config override for Codex.
- Activity line, todos, sub-agents, permission detection: out of scope (tiers 2–3).

## Assumptions
- ⚠ Codex calls `notify` with one JSON argument `{"type":"agent-turn-complete","thread-id":…}`;
  task 1 confirms the key names before any code is written.
- ⚠ `-c` is a root-level Codex flag, valid before the `resume` subcommand.
- ⚠ `codex resume <id>` accepts the `thread-id` from `notify` as the session id.
- Overriding `notify` hides a user's own `notify` from config.toml while in octo (documented).

## Touches
- `crates/octo-core/src/profile.rs` (modify), `crates/octo-core/src/engine.rs` (modify)
- `crates/octo/src/hook.rs`, `crates/octo/src/main.rs`, `crates/octo/src/config.rs` (modify)
- `docs/agents.md`, `docs/architecture.md` (modify), `docs/decisions/0047-codex-support.md` (new)

## Risks
- Codex isn't installed on the dev machine; formats come from memory until task 1.
- `notify` fires only on turn end: Waiting vs Working still leans on output heuristics
  at turn start (no `UserPromptSubmit` analogue), and permission prompts look like turns
  that are still running or plain waits.
- A resumed `codex` that fails fast relies on the existing fallback (`watch_resume`,
  engine.rs:542); check that it also covers a subcommand-style resume.
