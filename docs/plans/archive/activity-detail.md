Status: done 2026-12-11

# Activity detail
**Goal:** Show one line about what each agent is doing or waiting for ("Edit src/pane.rs", "Bash: cargo test", "Claude needs your permission to use Bash"), taken from hook payloads. Permission prompts go first in the attention order.
**ADR:** none yet. Write `docs/decisions/0016-activity-detail.md` at the end. This builds on 0003 (agent state), 0007 (notifications) and 0013 (attention queue).

## Decisions
- Wire type: `Activity { kind: ActivityKind, text: String }` with `ActivityKind { Tool, Permission, TurnDone }`. It goes in `PaneInfo.activity: Option<Activity>` and in `ClientMsg::Hook { activity }`. `PROTOCOL_VERSION` changes from 9 to 10, because postcard isn't self-describing.
- `octo hook` builds the activity from the **raw** event name plus the payload. `parse_event` drops the name, so the activity can't be built from its result. The text is cut to 80 chars on a char boundary, and the engine cuts it again so a hand-written hook can't push a long string.
- Mapping:
  - `PreToolUse`: Tool, built from `tool_name` and `tool_input`. Edit, Write and Read use `file_path`. Bash uses `command`, written as `Bash: <cmd>`. Any other tool shows its name only.
  - `Notification` with `notification_type == "permission_prompt"` (or, if that field is missing, a `message` containing "permission"): Permission, with `message` as the text.
  - Any other `Notification`: TurnDone, with `message` as the text.
  - `Stop` and `agent-turn-complete`: TurnDone, "Turn finished".
  - Every other event sends `None`.
- Lifetime: a hook call **replaces** the activity, so `None` clears it. Any state change in `PaneState::refresh` clears it first, and `Engine::hook` applies the new value after the refresh. So when a user answers a prompt (Waiting→Idle) or the pane exits, the activity goes away, and `PostToolUse` drops back to plain "working".
- The engine sends `PaneUpdated` when the activity changes, even if the state stays the same.
- Attention order: `waiting_by_age` sorts by `(kind != Permission, state_since, id)`. This changes both `Ctrl-Space o` and `Ctrl-Space a`.
- Notifications: the body is `"{name}: {activity.text}"` when there is an activity, and stays `"{name} is waiting"` otherwise.
- TUI: the tile header shows the text after the state label, dimmed, or in the waiting color for Permission. A row in the overview shows the activity in place of the mirror's last line when there is one.
- `octo ls`: a `DOING` column, 30 chars wide, before `COMMAND`. `--json` picks up the new field automatically.

## Assumptions
- ⚠ Claude Code's `Notification` payload has `notification_type` (`permission_prompt`, `idle_prompt`) and `message`. The keyword fallback covers versions without `notification_type`. Check this against a real payload by logging stdin in a test hook.
- The activity isn't persisted. The manifest has its own types, and a restored pane starts without one.
- Agents without hooks, such as Codex with the default config, show no activity. There's no fallback to the OSC title.

## Touches
- `crates/octo-protocol/src/{messages.rs,lib.rs}` (modify)
- `crates/octo-core/src/{engine.rs,pane.rs}` (modify)
- `crates/octo-server/src/{connection.rs,notify.rs}`, `crates/octo-server/tests/attach.rs` (modify)
- `crates/octo/src/{hook.rs,main.rs}` (modify)
- `crates/octo-tui/src/{app.rs,view.rs}` (modify)
- `docs/agents.md`, `docs/architecture.md` (modify), `docs/decisions/0016-activity-detail.md` (new)

## Risks
- Some Notification payloads may not say whether they're a permission prompt. In that case a permission prompt shows as TurnDone and isn't sorted first. It degrades gracefully.
- Tool input such as a Bash command can contain secrets. It will show up in desktop notifications and in `octo ls`. You chose that, and the ADR should say so.
- Adding the field breaks 7 `PaneInfo` literals in tests and 3 `ClientMsg::Hook` literals in tests. Task 2 fixes them all in one pass.
