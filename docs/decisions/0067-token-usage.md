# ADR 0067: Token usage and context in the sidebar

Status: Accepted, amended by [ADR 0069](0069-context-window-from-claude-code.md) (window size)
Date: 2026-12-17

## Context

An agent close to filling its context window looks the same in octo as a fresh one. Hook
payloads carry no usage, but they name the agent's transcript (`transcript_path`), and
both Claude Code and Codex log their token counts there.

## Decision

**The source is the transcript, and the hook is the only trigger.** `octo hook` forwards
the path as `ClientMsg::Hook.transcript`, except from a Codex sub-agent, whose payload
names the child's own log. After applying the hook's event, the daemon reads the file.
There is no file watcher or timer. A read error is logged at debug level and never fails
the hook. `PROTOCOL_VERSION` is 24.

**Reading is incremental.** `octo-core/src/usage.rs` keeps a `UsageReader` per pane with a
byte offset. A poll reads at most 8 MiB and consumes only whole lines (a single line that
fills the 8 MiB is skipped). It starts over if the path changes or the file shrinks, and
refuses anything that isn't a regular file, since opening a FIFO would block. The file is
read without the pane lock; only the result is applied under it
([ADR 0002](0002-screen-sync.md)), and a `PaneUpdated` is published only
if the usage changed.

**What is counted:**

| | Claude Code | Codex |
|---|---|---|
| Read from | `assistant` lines, once per `message.id`; sidechain and all-zero replies are skipped | the last `token_count` event with an `info` |
| Context | last reply's input + cache read + cache creation + output | `last_token_usage.total_tokens` |
| Input | sum of input + cache creation | `total_token_usage.input_tokens` − `cached_input_tokens` |
| Output | sum of output | `total_token_usage.output_tokens` |
| Window | 1M for models that are long by default (`CLAUDE_LONG_MODELS`), otherwise 200k, or 1M once the context has gone past 200k | `model_context_window`, if reported |

Cache reads count towards the context but not the session's tokens, which they would
dwarf.

**Lifetime.** `PaneInfo.usage` is cleared by a new session id and when the agent exits.
It isn't persisted: after a daemon restart, the first hook rereads the transcript.

**UI.** The sidebar's second line ends with `62% · 120k` (context fill, then input +
output). With less room only the percentage is drawn, then nothing. Todo progress takes
its space first; usage comes before the activity or status text, which is truncated. The
percentage is warn-colored from 80% and error-colored from 95%. Without a known window
only the tokens are shown. Nothing is added to the status line, the overview or the
phone.

## Consequences

- **Usage lags.** It changes only on a hook, and by one more hook if the agent writes the
  reply to the transcript after the hook fires. A large resumed transcript catches up
  8 MiB per hook, so the first numbers can be low.
- **The Claude percentage can be wrong.** The window isn't logged: `[1m]` on a model that
  isn't long by default reads against 200k until the context passes 200k, and
  `CLAUDE_CODE_DISABLE_1M_CONTEXT` isn't detected. `CLAUDE_LONG_MODELS` needs updating
  for new models.
- **The transcript formats are not a stable interface.** If either agent changes its
  lines, usage disappears or goes stale without an error.
- Agents without hooks, and agents whose hooks send no `transcript_path`, show no usage.
- Each pane's reader has its own mutex, held during the read, so a slow read delays only
  that agent's next reports. (At first one mutex guarded all readers.)

## Checked

Automated tests cover the parsers against fixtures for both agents, the reader (partial
lines, duplicate ids, truncation, a path change, the poll cap, the window), publishing
and clearing in the engine, path forwarding in `octo hook`, a hook through the server to
an attached client, and the sidebar line at several widths. The fixtures are fixed
samples, so they don't detect a format change in either agent.

Compared with the plan:

- Sidechain and all-zero (synthetic) Claude replies are skipped, as either would give a
  wrong context.
- The reader also refuses non-regular files and skips a line too long for one poll.
- "Todos win when space is short" holds, but usage in turn wins over the activity text.
