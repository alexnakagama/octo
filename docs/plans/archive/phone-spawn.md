Status: done 2026-12-16
# Start an agent from the phone
**Goal:** the phone view can start a new agent in a workspace octo already has, with a chosen profile, an initial prompt and an optional name.   **ADR:** to write as `docs/decisions/0062-phone-spawn.md` (extends 0052, 0054, 0055, 0034)

## Decisions
- New `[web] spawn` key, default `false`. It only works when `reply` is also on, so it gets reply's Tailscale/loopback bind check (`reply_bind`, web.rs:100) and needs no new bind logic.
- The device must have reply permission and the request must carry `X-Octo-Reply: 1` (the same gates as the reply route). No separate per-device spawn permission.
- One route: `POST /api/spawn`, JSON body `{"workspace": u32, "profile": str, "prompt": str, "name"?: str}`, ≤ `MAX_BODY` (4 KiB).
- The server builds the `SpawnRequest` itself. The phone can never send `command`, `cwd` or `env`: only a workspace id that exists and a configured profile name.
- `worktree: false`, the TUI dialog's first-use default (ADR 0034). The phone has no toggle.
- The prompt is required (an agent with no task is useless remotely). An empty or blank name becomes `None`, so the engine names the agent as the TUI does.
- The `shell` profile is refused (400): only agents.
- Success is `200 {"pane": id}`; the page then opens that row (the same as `#pane=` in ADR 0058).
- `reply_on: bool` becomes a `Copy` struct `Gates { reply, spawn }` passed through accept/serve/answer, so it doesn't turn into a list of bools.
- `/api/status` gains `"spawn": bool` (gates AND device) and `"profiles": [str]` (without `shell`, only when spawn is on). `"workspaces"` is already there.
- No postcard change, so `PROTOCOL_VERSION` stays the same.

## Assumptions
- ⚠ "Same as TUI" is read as worktree **off**. If phone agents should be isolated, flip it to `true` (one line in task 5).
- `Engine::spawn` already types `req.prompt` per the profile's `PromptMode` (ADR 0010). Check this in task 5's test.
- `Engine::spawn` returns `UnknownProfile` for a name that isn't configured, so the route needs no pre-check of its own beyond `shell`.

## Touches
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs` (modify)
- `crates/octo-server/src/web.rs` (modify: config, gates, route, handler, status, tests)
- `crates/octo-server/src/web/index.html` (modify: new-agent sheet)
- `README.md`, `docs/agents.md`, `docs/decisions/0062-phone-spawn.md` (new), status lines of 0051/0052

## Risks
- A custom profile with no prompt mode may ignore the prompt; the agent starts idle. Acceptable; document it.
- There is no rate limit: a paired device could start many agents. Paired + Tailscale + opt-in is the trust boundary. Note it in the ADR.
- If the worktree default is ever flipped, `worktree::create` errors (dirty repo, name taken) need a clear status code. Today that's 500 with the error text.
