# ADR 0069: Context window from Claude Code's status line

Status: Accepted, amended by [ADR 0070](0070-context-percentage-from-claude-code.md)
Date: 2026-12-17

Amends [ADR 0067](0067-token-usage.md) (where the window size comes from).

## Context

The context gauge divides the tokens in the window by the window's size. Claude Code's
transcript names the model but not the window, so octo guessed it from the model:
1M for the 5.x models. Claude Code doesn't always give a session the model's full
window. With Opus 5.5 on a 400k window, `/context` read 15% and octo 6%.

Claude Code reports the window (`context_window.context_window_size`) only to its
`statusLine` command. Hook payloads and the transcript don't carry it.

## Options considered

- Keep guessing from the model. That's wrong whenever Claude Code picks a smaller
  window, and octo can't tell when that happens. Rejected.
- A config key for the window size per profile. It has to be kept in step with Claude
  Code by hand. Rejected.
- Have octo's `statusLine` report the window, and have it wrap the user's own status
  line so that one keeps working (chosen).

## Decision

**`octo statusline`.** The `--settings` octo passes to `claude` panes
([ADR 0003](0003-agent-state.md)) now also set
`"statusLine": {"type": "command", "command": "<octo> statusline"}`. The command:

1. reads the JSON Claude Code pipes to it (at most 1 MiB, waiting at most 1 s);
2. sends `ClientMsg::ContextWindow { pane, window }` when it runs in an octo pane and
   the size is known and not 0, waiting at most 500 ms;
3. at the same time, runs the user's status line with the same input through
   `/bin/sh -c`, prints its stdout and exits with its exit code.

The user's command is the argument (`octo statusline '<command>'`), if there is one.
Otherwise it's the first command `statusLine` in the project's
`.claude/settings.local.json`, then the project's `.claude/settings.json`, then
`$CLAUDE_CONFIG_DIR/settings.json` (default `~/.claude`). The project is the payload's
`workspace.project_dir`, else its `cwd`. The lookup happens on every run, so editing
the settings applies right away. With no status line set, it prints nothing, as Claude
Code does. The user's command runs with `OCTO_STATUSLINE=1`, and `octo statusline`
does nothing when that is set, so it can't run itself in a loop.

`padding` and `refreshInterval` are part of the setting, not the command, so they are
copied from the user's own settings file when the pane starts. Project-level values
aren't copied.

**Engine.** The reported size is kept in the pane's `UsageReader` and replaces the
guess from then on, including for usage already published. A new conversation
restarts the reader but keeps the size, because it belongs to the running agent, not
the transcript. The pane exiting drops it. Codex reports its own window in its rollout
and is unchanged. Until the first report, the guess stays as the fallback.

**The percentage** is tokens ÷ `context_window_size`. Claude Code's `used_percentage`
is measured against the auto-compact window and reads higher. (Superseded by
[ADR 0070](0070-context-percentage-from-claude-code.md), which shows `used_percentage`.)

`PROTOCOL_VERSION` is 25.

## Consequences

- The gauge matches `/context`, including when the window changes with the model.
- A `statusLine` from managed settings beats the one octo passes, and
  `disableAllHooks` or `allowManagedHooksOnly` turn it off. Then octo falls back to the
  guess.
- The user's status line runs one process deeper. That costs a few milliseconds
  and a short connection to the daemon on each update.
- `OCTO_AGENT_HOOKS=off` turns the status line off along with the hooks.
