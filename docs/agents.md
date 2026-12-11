# Agent setup

octo detects agent state with heuristics out of the box (ADR 0003). For exact
state, let the agent report it with `octo hook <event>`. Every octo pane sets
`OCTO_PANE_ID` and `OCTO_SOCKET`. Outside octo the hook does nothing and exits 0,
so it's safe to configure globally.

Events octo understands (case and separators don't matter):

| octo state | Event names                                                  |
|------------|--------------------------------------------------------------|
| working    | `working`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`    |
| waiting    | `waiting`, `Notification`, `Stop`, `agent-turn-complete`      |
| idle       | `idle`, `SessionStart`                                       |

Once a pane receives any hook event, hooks take over from the heuristics for that
pane.

## Claude Code

In `~/.claude/settings.json` (TODO(verify) against the current Claude Code hooks
documentation):

```json
{
  "hooks": {
    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": "octo hook UserPromptSubmit" }] }],
    "PreToolUse":       [{ "hooks": [{ "type": "command", "command": "octo hook PreToolUse" }] }],
    "Notification":     [{ "hooks": [{ "type": "command", "command": "octo hook Notification" }] }],
    "Stop":             [{ "hooks": [{ "type": "command", "command": "octo hook Stop" }] }]
  }
}
```

## Codex

In `~/.codex/config.toml` (TODO(verify): Codex passes a JSON argument, which
`octo hook` ignores):

```toml
notify = ["octo", "hook", "agent-turn-complete"]
```

## Other agents

Anything that can run a command on an event can call `octo hook working|waiting|idle`.
Without hooks, the heuristics apply: recent output means working; quiet after
output, or a bell, means waiting.
