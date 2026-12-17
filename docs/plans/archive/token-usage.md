Status: done 2026-12-17
# Token usage and context
**Goal:** Show each agent's context-window fill and session tokens (e.g. `62% · 120k`) in the sidebar, for Claude Code and Codex.   **ADR:** none yet (task 9 writes 0067)
## Decisions
- Source is the agent's own transcript (`transcript_path` in hook payloads): Claude `~/.claude/projects/*.jsonl`, Codex `rollout-*.jsonl`. Nothing reads these files today; hooks carry no usage.
- `octo hook` only forwards the path (new `transcript` field on `ClientMsg::Hook`). The daemon reads it **incrementally** (byte offset per pane), so a hook never rescans the whole file.
- Reader lives in `octo-core/src/usage.rs` (pure line parsers + `UsageReader`), so it can be tested in-process. File I/O happens **outside the pane lock**, and only the result is applied under it (ADR 0002).
- Claude: dedupe assistant lines by `message.id` (one reply is logged once per content block). Context = last reply's `input + cache_read + cache_creation + output`. Totals add up over unique replies.
- Codex: the last `event_msg`/`token_count` line gives `info.total_token_usage`, `info.last_token_usage` and `info.model_context_window` directly.
- Shown "tokens" = uncached input + output; cache reads are left out because they balloon the number. Codex `input_tokens` includes `cached_input_tokens`, so subtract it.
- Claude window: 1M if the last reply's `message.model` is long by default (Fable/Mythos 5.x, Opus 4.7+, Sonnet 5.x, Haiku 5.5); otherwise 200k, or 1M once context has gone past 200k (covers `[1m]`, which isn't logged). `CLAUDE_CODE_DISABLE_1M_CONTEXT` is not detected. Codex uses the window it reports.
- Ignore `transcript_path` from Codex sub-agent payloads (`from_codex_subagent`), because it points at the child's rollout.
- On a new session id, clear usage together with todos/subagents. Usage is not persisted; after a restore, the first hook rescans.
- Protocol: `PaneInfo.usage: Option<TokenUsage>`, `ClientMsg::Hook.transcript: Option<String>`, `PROTOCOL_VERSION` 23→24.
- UI: sidebar only (user's choice). Not on the status line, the overview cards or the phone.
## Assumptions
- ⚠ `transcript_path` is present on Claude PostToolUse/Stop/UserPromptSubmit payloads and on Codex parent payloads. Fixtures show it for Codex child events and Claude `todowrite.json`.
- ⚠ Claude writes the assistant line before PostToolUse/Stop fire. If it writes later, usage lags by one hook, which is acceptable.
- ⚠ Codex rollout line shape: `{"type":"event_msg","payload":{"type":"token_count","info":{...}}}`. `info` may be null.
- The hook stays the only trigger: no file watcher or polling timer.
## Touches
- `crates/octo-protocol/src/{messages.rs,lib.rs}` (modify)
- `crates/octo-core/src/usage.rs` (new), `crates/octo-core/src/{engine.rs,pane.rs,lib.rs}` (modify)
- `crates/octo-core/tests/fixtures/usage/{claude.jsonl,codex.jsonl}` (new)
- `crates/octo/src/hook.rs`, `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` (modify)
- `crates/octo-tui/src/usage.rs` (new), `crates/octo-tui/src/{view.rs,lib.rs}` (modify)
## Risks
- The first read of a large resumed transcript (tens of MB) happens on the daemon's connection path. Cap each poll at 8 MiB and pick up the rest on the next hook.
- A line can be half-written at EOF. Only consume up to the last `\n`.
- The file can be truncated or replaced (`/clear`, compaction or a new path). Reset the reader when the path changes or the length shrinks.
- `PaneInfo { .. }` literals in 9 files (notify.rs, push.rs, status.rs, view.rs, app.rs, main.rs and others) need the new field.
