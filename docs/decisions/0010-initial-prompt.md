# ADR 0010: Initial prompt and `octo send`

Status: Accepted, amended by [ADR 0034](0034-new-agent-dialog.md) (the TUI sends a prompt)
Date: 2026-12-11

## Context

Starting an agent on a task took two steps: open the pane, then type the task into
it. Scripts and the CLI had no way to hand a task to an agent, or to type into a
pane that was already running.

## Options considered

### A. Spawn, then send `Input` from the CLI
No protocol change, but input typed into claude or codex while their TUI is still
starting can be dropped.

### B. Fold the prompt into `command` on the client
Simple, but `command` becomes `requested_command`, which the saved panes store. A
restore would send the task again.

### C. A `prompt` field in `SpawnRequest`, delivered by the daemon (chosen)

## Decision

**Option C.**

- `SpawnRequest.prompt: Option<String>`. It is not part of `requested_command`, so
  saved panes never store it and restore (and its fresh-start fallback) uses
  `prompt: None`. `PROTOCOL_VERSION` goes from 4 to 5.
- Each profile has a `PromptMode`. `Argument` (built-in `claude` and `codex`)
  appends `-- <prompt>` to the command; the `--` keeps a prompt that starts with `-`
  from being read as a flag. `Typed` (`shell`, config profiles, custom `-- cmd`)
  writes the prompt plus `\r` to the PTY right after start; the PTY buffers it until
  the program reads.
- Config profiles take an optional `prompt = "argument" | "typed"` (default
  `typed`).
- `octo new -p/--prompt` is octo's own flag and is not passed to the agent. The TUI
  spawn dialog sends `prompt: None`.
- `octo send <pane> <text>` resolves the pane on the client from `Welcome.panes`: a
  number is a `PaneId`, otherwise the name must match exactly one pane. It sends the
  text as one `Input`, then `\r` as a second `Input` 250 ms later (100 ms until Codex
  support, which it was too short for) so agent TUIs don't
  treat the Enter as part of a paste. `--no-enter` skips it. It connects without
  autostarting the daemon.

## Consequences

- A prompt sent to a pane that is still starting can be lost if the program
  discards buffered input; only `Typed` panes are exposed to that.
- The `claude -- <prompt>` and `codex -- <prompt>` forms were not checked by hand
  against the real agents (manual check skipped). If an agent rejects `--`, change
  `prompt_args` in `octo-core`.
- If 250 ms is too short for Enter to register in some agent, raise the delay rather
  than add protocol support.
