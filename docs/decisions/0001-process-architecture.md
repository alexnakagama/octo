# ADR 0001: Process architecture: client/server from day one

Status: Proposed
Date: 2026-12-11 (revised the same day: the first draft recommended a single process
with a daemon later; it was never accepted. The new constraints "scalable and
maintainable" changed the outcome.)

## Context

octo is a terminal multiplexer for coding agents (Claude Code, Codex, …), in Rust with
ratatui. This decision fixes which process owns the agents' PTYs and terminal state.
It is the most expensive decision to reverse, because every feature sits on top of it.

Constraints:
- **Agents are long-running** (minutes to hours). Closing a terminal or dropping an SSH
  connection must not kill them.
- **Scalable**: tens of agents per machine, several clients watching the same session,
  and room to grow toward remote or web clients without a redesign.
- **Maintainable**: boundaries enforced by the compiler and the wire format, not by
  discipline; each part testable without a real terminal.
- **Native-feeling latency** in the focused pane (well under a frame, about 16 ms).
- **octo owns rendering.** Agent-aware UI (status, attention badges) is the reason it
  exists, and it should be a standalone tool, not a plugin of another multiplexer.
- Linux first, macOS should work, Windows out of scope (Unix sockets, Unix PTYs).
  *(assumed)*

Checked facts (2026-12-11): `zellij-tile` 0.46.1's plugin API can open command panes,
write to panes, and read pane contents (`PaneRenderReport`, `ReadPaneContents`
permission). `tokio` 1.54 provides `UnixListener`/`UnixStream`.

## Options considered

### A. Single process, PTYs owned by the UI
Simplest and fastest, but agents die with the terminal. Adding persistence later
means rewriting the core. Fails the long-running constraint.

### B. Single process with a daemon-shaped internal boundary; daemon later
(The first draft's recommendation.) The core and the UI talk over in-process channels;
the daemon comes in milestone 2. It's fast to start, but the hard parts (attach,
resync, lifecycle, multi-client) are postponed, not avoided. Code written before the
socket exists tends to depend on in-process shortcuts. With scalability now a
stated goal, the deferral saves little and risks a rework.

### C. A plugin for zellij
octo as a zellij plugin plus layouts. Persistence, panes, and emulation come for free,
and the plugin API can read and write panes. But octo becomes a zellij add-on: users
need zellij, the UI is limited to what plugins can draw, and octo is tied to a 0.x
API that breaks between releases. That contradicts the product goal of a standalone
multiplexer.

### D. Client/server from day one (recommended)
`octo` (the client) connects to a per-user daemon over a Unix socket and starts the
daemon if it isn't running. The daemon owns every PTY, one terminal-state mirror per
pane, and agent state. Clients are ratatui frontends with their own screen mirrors.
The engine that manages sessions (`octo-core`) knows nothing about sockets, so it can
be tested in-process. The socket layer (`octo-server`) is a thin adapter. This is how
tmux and zellij themselves work.

```
 ┌ octo (client) ┐                ┌──────────── octo server (daemon) ────────────┐
 │ tui           │  Unix socket   │ server ──▶ core engine ──▶ PTY ──▶ agent     │
 │ vt100 mirrors │◀──── frames ──▶│ (conns)   (panes, vt100,  ◀──── output       │
 └───────────────┘                │            agent state)                      │
 ┌ octo hook ────┐  one-shot msg  │                ▲                             │
 │ (from agent)  │───────────────▶│────────────────┘                             │
 └───────────────┘                └──────────────────────────────────────────────┘
```

## Comparison

Dominant criteria: persistence, scalability (clients and panes), and maintainability
(enforced boundaries, testability).

| Criterion                    | A        | B            | C (zellij) | D            |
|------------------------------|----------|--------------|------------|--------------|
| Agents survive the UI        | ❌       | milestone 2  | ✅         | ✅           |
| Multi-client, remote later   | ❌       | later rework | limited    | ✅           |
| Boundary enforced by         | nothing  | code review  | zellij     | wire + crates|
| Owns rendering / standalone  | ✅       | ✅           | ❌         | ✅           |
| Time to first prototype      | fastest  | fast         | fast       | medium       |
| Moving parts                 | fewest   | few → many   | external   | many         |

## Decision

**Option D.** It is the only option that meets persistence, multi-client scale, and a
standalone product at once. The extra up-front work (framing, handshake, autostart,
resync) is well understood and bounded. The session engine stays independent of the
transport, so most logic is tested without sockets.

## Consequences

- Gains: agents survive UI crashes, closed terminals, and dropped SSH; any number of
  clients can attach; the protocol is a stable seam for future frontends (web, remote).
- Costs / risks accepted: more moving parts before the first demo; debugging spans two
  processes (mitigation: `octo server --foreground` and file logging); a protocol to
  version (see ADR 0004).
- If the daemon crashes, every agent is lost (same as tmux). Keep the daemon small and
  panic-free; push complexity into the client.
- Revisit if: Windows becomes a target (needs named pipes and ConPTY); or the daemon
  becomes a reliability problem (consider one process per session).

## Follow-ups

- ADR 0002: screen synchronization and terminal emulation.
- ADR 0003: agent state detection.
- ADR 0004: workspace layout and wire protocol.
