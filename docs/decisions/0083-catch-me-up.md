# ADR 0083: Catch me up

Status: Accepted
Date: 2026-12-19

Builds on [ADR 0067](0067-token-usage.md) (hooks name the agent's transcript) and
sits next to [ADR 0078](0078-away-digest.md), which summarizes every agent at once.

## Context

Coming back to one agent, you have to scroll to find what you asked it, what it has
done since and whether it needs something. The screen holds only the tail of that,
and the away digest counts turns and files without saying what was asked or
answered.

## Decision

`Ctrl-B b`, or "Catch me up" in the palette, opens a dialog on the focused agent:
"You asked", "It did", "It said" and "Needs now". It covers everything since the
latest prompt.

- **It is read from the agent's own transcript, with no model call**, so it is
  instant, free and works offline. Claude Code and Codex are read.
- **Read on request**, from the transcript's last 16 MiB. The only thing kept is
  the path, per pane, which hooks already send. A new conversation clears it.
- **`octo-core` returns data** (`CatchUp`): the prompt (500 characters at most),
  the last reply (4000), the number of shell commands, and up to 8 files, newest
  first, plus the total. The TUI words it and takes "Needs now" from
  `PaneInfo.state` and `activity`, so that part stays live while the dialog is open.
- **The daemon answers off the connection**, as parsing a large file must not stall
  the client. `PROTOCOL_VERSION` 32 → 33.
- **Its own `Mode::CatchUp`**, not a reuse of the pull request preview, where Enter
  sends text to the agent. Here `Enter`, `Esc` and `q` only close. The key is `b`
  ("brief"), as `c` and `u` are taken.
- **The text is untrusted** and is cleaned line by line before it is drawn. Only a
  regular file is opened, so a path naming a FIFO can't block the daemon.

Both transcript formats are undocumented, so unknown records are skipped.

- Claude Code: a prompt is a `user` record a person typed. Meta, sidechain, compact
  summary, tool result and interruption records are skipped, and a slash command is
  shown as `/name args`. Commands are `Bash` tool uses, files come from the editing
  tools, and the reply is the last text block.
- Codex: `item_completed` events of type `UserMessage`, `AgentMessage`,
  `CommandExecution` and `FileChange`.

Rejected: asking a model to summarize. It costs tokens and time, and needs a key or
a running agent.

## Consequences

- A restored or restarted pane has no path until its first hook, and shells and
  agents without hooks never have one. Both flash "no conversation to catch up on
  yet".
- A prompt older than the last 16 MiB isn't found. The dialog says "no prompt
  found" and counts only what is in that tail.
- A Claude prompt typed mid-turn may be logged as a `queued_command` attachment.
  None was found to confirm it, so such a prompt would be missed.
- The shape of Codex `FileChange` is unconfirmed (none in the local 0.177.4
  rollouts). An unknown shape lists no files.
- Older Codex rollouts without `item_completed` show "no prompt found".
- Commands and files are counted when the tool is called, even if it then failed or
  was denied.
- Running daemons need `octo kill-server` after upgrading.
- TUI only: no CLI or phone view.

## Deviations from the plan

None in behavior. The plan didn't mention that "Needs now" is shown even when the
other parts are empty.
