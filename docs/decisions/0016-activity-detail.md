# ADR 0016: Activity detail (one line about what an agent is doing)

Status: Accepted
Date: 2026-12-11

## Context

The state label (working, waiting, idle) says little. With several agents you can't
tell a permission prompt from a finished turn, or what a working agent is touching.
Claude Code already pipes a JSON payload to every hook, and `octo hook` read it only
for `session_id`. Builds on [0003](0003-agent-state.md) (agent state),
[0007](0007-daemon-notifications.md) (notifications) and
[0013](0013-attention-queue.md) (attention queue).

## Decision

- **Wire type:** `Activity { kind: ActivityKind, text }` with `ActivityKind { Tool,
  Permission, TurnDone }`, in `PaneInfo.activity: Option<Activity>` and
  `ClientMsg::Hook { activity }`. `PROTOCOL_VERSION` 9 → 10.
- **`octo hook` builds it** from the raw event name plus the payload (`parse_event`
  drops the name). Text is cut to 80 chars on a char boundary, newlines become
  spaces; the engine cuts it again so a hand-written hook can't push a long string.
  - `PreToolUse` → Tool: `Edit|Write|Read <file_path>`, `Bash: <command>`, other tools
    by name only.
  - `Notification` with `notification_type == "permission_prompt"` (or, without that
    field, a `message` containing "permission") → Permission, text is `message`.
    Other notifications → TurnDone with `message`.
  - `Stop`, `agent-turn-complete` → TurnDone, "Turn finished".
  - Every other event sends `None`.
- **Lifetime:** a hook call replaces the activity (`None` clears it). A state change
  clears it first (`PaneState::refresh`), then `Engine::hook` applies the new value.
  Answering a prompt, exiting, or `PostToolUse` therefore drops back to plain state.
  The engine sends `PaneUpdated` when only the activity changed.
- **Attention order:** `waiting_by_age` sorts by `(kind != Permission, state_since,
  id)`, so permission prompts come first for `Ctrl-Space o` and `Ctrl-Space a`.
- **Shown in:** the daemon notification body (`"<name>: <text>"`, also
  `OCTO_NOTIFY_BODY`; `"<name> is waiting"` without activity), the tile header (after
  the state label, waiting color for Permission), the overview row (instead of the
  last mirror line) and a `DOING` column in `octo ls` (30 chars, `-` if none;
  `--json` has the field).
- Not persisted: a restored pane starts without activity. No fallback for agents
  without hooks.

## Consequences

- **Secrets:** tool input such as a Bash command can contain secrets. It now appears in
  desktop notifications, `OCTO_NOTIFY_CMD`'s environment, `octo ls` and its JSON, and
  on screen to every attached client. Accepted on purpose.
- The `Notification` payload fields (`notification_type`, `message`) were taken from
  Claude Code's documented hook input and not checked against a live payload. If a
  version omits them, a permission prompt shows as TurnDone and isn't sorted first.
- The activity can be stale for a moment: it lives until the next hook or state change.

## Deviations from the plan

None.
