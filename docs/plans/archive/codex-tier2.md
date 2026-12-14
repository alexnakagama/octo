Status: done 2026-12-14
# Codex support tier 2: turn start and approval prompts
**Goal:** `codex` panes show an approval dialog as a permission wait, and a queued prompt
is never typed into it. If Codex's `hooks` feature works without user setup, report turn
starts and tool calls from it too.
**ADR:** extends [0047](../../decisions/0047-codex-support.md), [0046](../../decisions/0046-queued-prompts.md); new 0048.

## Decisions
- **Screen guard always ships.** Codex panes scan the visible screen for the approval
  dialog and set `ActivityKind::Permission`. `PaneState::deliver` already holds the queue
  on that (pane.rs:124-131), so the guard needs no change to the queue.
- The detected prompt lives in a `PaneState` field. `refresh` (pane.rs:95-104) restores it
  instead of clearing `activity`, and `Engine::hook` keeps it when the payload has no
  activity. Otherwise going quiet into Waiting would wipe it.
- Only panes judged Codex (`reports_only_turn_ends`, engine.rs:1401-1412) are scanned,
  so Claude and shell panes pay nothing.
- **The hooks route depends on task 1.** Ship tasks 5–7 only if Codex hooks can be
  turned on per run (through `-c` or env) with no persisted trust and no change to the
  user's files. If they need trust, stop after task 4, and record that and the reason in
  ADR 0048.
- No new `AgentState` and no `HookEvent` variant: Permission stays an `Activity`, as it
  is for Claude. No protocol change, no `PROTOCOL_VERSION` bump.

## Assumptions (checked by task 1, codex-cli 0.177.4, 2026-12-14)
**Dialogs** (screens in `crates/octo-core/tests/fixtures/codex/`):
- Exec (`exec.txt`, `exec_multiline.txt`): `Would you like to run the following command?`,
  optional `Reason:`, the command after `$ ` (further lines have no `$ `), a numbered
  choice list starting `› 1. Yes, proceed (y)`, and the footer
  `Press enter to confirm or esc to cancel`.
- Patch (`patch.txt`): `Would you like to make the following edits?`, `Destination: <path>`,
  same list and footer.
- `answered.txt` is the negative case: after approval the dialog is gone and the
  transcript says `✔ You approved codex to run …`.
- Network: **not captured**. Blocked hosts failed without a prompt in every setup tried.
  The binary holds `Do you want to approve network access to "<host>"?`; match that title,
  but it is untested against a real screen. The binary also holds `Would you like to grant
  these permissions?` and `Would you like to send input to the existing terminal?`.
- The `untrusted` approval policy no longer exists (`on-request` and `never` only).

**Hooks:**
- Events seen: `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PermissionRequest`,
  `PostToolUse`, `Stop`. Also accepted in config, not seen firing: `Interrupt`,
  `SubagentStart`, `SubagentStop`.
- Payload is JSON on **stdin** (no extra argv), with `hook_event_name`, `session_id`,
  `turn_id`, `transcript_path`, `cwd`, `model`, `permission_mode`; tool events add
  `tool_name` (`Bash`) and `tool_input.command`; `PermissionRequest` adds
  `tool_input.description`. Claude's keys, so hook.rs `activity()` can be reused.
- Per run: `-c 'hooks.<Event>=[{hooks=[{type="command",command="…"}]}]'`.
- Untrusted `-c` hooks block startup with a `Hooks need review` screen.
- Trust can also be passed per run: `-c 'hooks.state={"/<session-flags>/config.toml:
  <event_snake_case>:0:0"={trusted_hash="sha256:…"}}'`. With it there is no screen, the
  hooks run, `config.toml` is not written, and a user's own trusted hooks still run.
- The hash is SHA-256 of compact, key-sorted JSON:
  `{"event_name":"stop","hooks":[{"async":false,"command":"…","timeout":600,"type":"command"}]}`.
- `--dangerously-bypass-hook-trust` also works around trust, but for **every** hook,
  including a repository's. Do not use it.

**Gate for tasks 5–7: open.** Hooks can be turned on per run with no persisted trust and
no change to the user's files, provided octo computes the hashes itself (`sha2`).

## Touches
- `crates/octo-core/src/prompt.rs` (new), `crates/octo-core/src/lib.rs`, `pane.rs`,
  `agent.rs`, `engine.rs` (modify)
- Conditional: `crates/octo-core/src/profile.rs`, `crates/octo/src/hook.rs` (modify)
- `docs/agents.md`, `docs/decisions/0048-codex-approvals.md` (new)

## Risks
- Screen matching breaks when Codex rewords its dialog. Keep the patterns in one place
  and test them against captured screens. If nothing matches, the pane falls back to
  tier-1 behavior.
- A false positive (the agent prints dialog-like text) only holds the queue and shows
  permission until the screen changes. That is safe, but noisy.
- Calling `emulator.text(false)` on every output chunk costs time. Scan at most every
  ~100 ms, or only when the tracker goes quiet.
- The trust hash is internal to Codex. If it changes, every hooked `codex` pane opens on
  `Hooks need review` (not a silent fallback), and a queued prompt could be typed into it.
  `OCTO_AGENT_HOOKS` turns hooks off. Review this before starting task 5.
