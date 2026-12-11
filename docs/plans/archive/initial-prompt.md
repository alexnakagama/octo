Status: done 2026-12-11

# Initial prompt and `octo send`
**Goal:** `octo new <profile> -p "<task>"` starts an agent already working on a task; `octo send <pane> "<text>"` types into a running pane (id or name), then Enter.
**ADR:** none yet (write 0010 at the end).

## Decisions
- `SpawnRequest.prompt: Option<String>` sent to the daemon, not folded into `command` on the client. This keeps it out of `requested_command`, so the saved panes never store it and restore never sends it again. Incompatible postcard change → `PROTOCOL_VERSION` 4 → 5.
- Each profile chooses how the prompt is delivered with `PromptMode { Argument, Typed }`. claude and codex use `Argument` (appended as `-- <prompt>` after the hook args). shell and config profiles default to `Typed`, which writes the prompt plus `\r` to the PTY right after start; the PTY buffers it until the program reads. A custom `-- cmd` command always uses `Typed`.
- Config profiles get an optional `prompt = "argument" | "typed"` key.
- `-p/--prompt` is octo's own flag and is never passed through to the agent.
- `octo send` resolves the pane on the client from `Welcome.panes`. A numeric target is a `PaneId`; otherwise it must match exactly one pane name, and duplicate names are an error. It sends the text as one `Input` and Enter (`\r`) as a second `Input` 100 ms later, so agent TUIs don't treat the Enter as part of a paste. `--no-enter` skips the Enter.
- `send` never autostarts the daemon (`connect`, not `connect_or_start`): with no daemon there are no panes to send to.
- TUI spawn dialog: out of scope; it sends `prompt: None`.
- Rejected: spawning, then sending `Input` from the CLI. That needs no protocol change, but typed input to claude or codex can be dropped while their TUIs start up.

## Assumptions
- ⚠ `claude -- "<prompt>"` and `codex -- "<prompt>"` start an interactive session with that prompt. Check by hand in task 7. If `--` is rejected, append the bare prompt.
- A pane's state goes from Starting to Working through the existing hooks and heuristics, with no special handling for the prompt.
- Restore builds its `SpawnRequest` with `prompt: None` (`engine.rs:198`), which includes the fallback that starts the pane fresh when resuming fails.

## Touches
- `crates/octo-protocol/src/{messages.rs,lib.rs}` (modify)
- `crates/octo-core/src/{profile.rs,engine.rs}` (modify)
- `crates/octo/src/{main.rs,config.rs}` (modify)
- `crates/octo-tui/src/app.rs`, `crates/octo-server/tests/attach.rs` (add `prompt: None` to their `SpawnRequest` literals, and add a test)
- `docs/agents.md`, `docs/architecture.md`, `docs/decisions/0010-initial-prompt.md` (new)

## Risks
- A prompt that starts with `-` would be parsed as a flag without the `--`. The `--` guards against that, as long as the agent accepts it (see the assumption above).
- Claude may detect a paste by input timing. If 100 ms isn't enough for Enter to register, increase the delay rather than adding protocol support.
