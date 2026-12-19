Status: done 2026-12-19
# Catch me up
**Goal:** `prefix b` on the focused agent opens a dialog: what you last asked, what it did since, what it needs now.   **ADR:** to write, `docs/decisions/0083-catch-me-up.md` (task 7)
## Decisions
- Built from the agent's own transcript, no model call: instant, free, offline.
- Covers everything since your latest prompt to that agent.
- Claude Code and Codex. Shells and other agents get an error flash.
- Read on request from the transcript's last 16 MiB. Nothing new is cached except the path, which octo already receives from hooks but drops.
- `octo-core` returns data (`CatchUp`); the TUI words it and adds "needs now" from `PaneInfo.state`/`activity`, so that part is live.
- Answered through `off_connection`, as parsing up to 16 MiB must not stall the client.
- Key `b` ("brief"), as `c` and `u` are taken; also in the palette. `PROTOCOL_VERSION` 32 → 33.
- Own `Mode::CatchUp`, not a reuse of `PrPreview`, where Enter sends text to the agent.
## Parsing rules
- A new prompt resets message, commands and files.
- Claude prompt: `type:"user"`, content a string or `text` blocks, `origin.kind` absent or `human`. Skip `isMeta`, `isSidechain`, `isCompactSummary`, `tool_result`, text starting `[Request interrupted`, and text starting `<` unless it starts `<command-message>`; show that one as `/name args` from `<command-name>`/`<command-args>`.
- Claude reply: non-sidechain `assistant`; the last `text` block is the message, `Bash` tool uses count as commands, files come from the tools in `touched_file` (`crates/octo/src/hook.rs:280-295`).
- Codex: `event_msg` with `payload.type:"item_completed"`, by `payload.item.type`: `UserMessage` and `AgentMessage` (`content[].text`), `CommandExecution` (count), `FileChange` (keys of `changes`).
## Assumptions
- ⚠ Codex `FileChange` did not occur in the local rollouts (0.177.4), so its shape is unconfirmed. Parse it leniently: an unknown shape means no files, not an error.
- ⚠ A Claude prompt typed mid-turn may be logged as an `attachment` (`queued_command`); none from a person were found locally. Such a prompt is missed until confirmed.
- Both transcript formats are undocumented, so unknown records are skipped.
- Older Codex rollouts without `item_completed` show "no prompt found".
## Touches
- `crates/octo-core/src/catch_up.rs` (new), `crates/octo-tui/src/catch_up.rs` (new)
- `octo-protocol` messages, core `engine.rs`/`pane.rs`, server `connection.rs`, TUI `app.rs`/`view.rs`/`status.rs`/`commands.rs`/`help.rs`, README, docs (modify)
## Risks
- A restored or restarted pane has no path until its first hook, so it says "no conversation to catch up on yet".
- Transcript text is untrusted: pass it through `printable` line by line before drawing.
- The protocol bump means running daemons need `octo kill-server` after upgrading.
