# ADR 0003: Agent state detection

Status: Proposed
Date: 2026-12-11

## Context

octo's main feature is knowing what each agent is doing: **working**, **waiting for
you**, **idle/done**, or **exited**. It also notifies you when an agent needs
attention. This has to work for agents with different capabilities, and it has to
grow to new agents without code changes in the core.

Signals available:
- **Process lifecycle** from the PTY: always available and exact, but only says
  "running" or "exited".
- **Agent hooks**: Claude Code can run a command on events (prompt submitted, needs
  permission, turn finished), and Codex can run a notify program when a turn
  completes. Exact, but each agent is different. *(Verify each agent's hook names when
  implementing its profile.)*
- **Terminal signals** from the emulator: output activity, bell, window title changes
  (`vt100` callbacks). Available for every agent, but heuristic.

## Options considered

### A. Screen scraping only
Match agent-specific text on the screen ("Do you want to proceed?"). Works without
setup, but breaks whenever an agent changes its UI, and it's costly to check every
pane's screen.

### B. Hooks only
Exact, but agents without hooks (or not configured) show nothing.

### C. Layered signals with per-agent profiles (recommended)
A state machine per pane combines signals by priority:
1. **Exit** (PTY) always wins → `Exited(code)`.
2. **Hook events** come from `octo hook <event>`, run by the agent's own hook system.
   octo sets `OCTO_PANE_ID` and `OCTO_SOCKET` in every pane's environment, so the hook
   reaches the right pane with no configuration. Recent hook events take precedence
   over heuristics.
3. **Heuristics** fill in when no hook has spoken recently: output in the last
   *N* ms → `Working`; a bell or a quiet period after activity → `Waiting`.

An **agent profile** (built-in for now, TOML config later) defines the command, the
environment, and which signals to trust. The core sees only the profile's data, never
agent-specific code.

## Decision

**Option C.** Hooks give exact state where available, heuristics give coverage
everywhere, and profiles keep agent-specific details out of the core. Screen
scraping (A) can be added to a profile later as one more signal, if a specific agent
needs it.

Amendment: the `shell` profile isn't an agent. Its panes go idle (not waiting)
when quiet, and ignore output drawn on the alternate screen.

## Consequences

- Gains: works for any command on day one; exact for agents with hooks; new agents
  need only a profile.
- Costs / risks: heuristic thresholds need tuning; users must add a hook entry to
  their agent's config for exact state. Mitigation: a future `octo setup claude`
  command can install it.
- The state machine is pure (signals and timestamps in, state out) and unit-tested
  without PTYs.
- Revisit if: agents start exposing a standard status protocol (e.g. over ACP or
  OSC sequences). Prefer it over heuristics.
