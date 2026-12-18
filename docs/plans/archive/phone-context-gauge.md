Status: done 2026-12-18

# Phone context gauge
**Goal:** Show how full each agent's context is on the phone page, and offer a `/compact` chip when it is nearly full.   **ADR:** 0081 (extends 0063, 0067, 0070)
## Decisions
- `percent()` moves from `octo-tui` to a `TokenUsage` method in `octo-protocol` — the TUI and the web then can't disagree. No wire change, so no `PROTOCOL_VERSION` bump.
- `/api/status` gains per pane `"context": <percent>` or `null` — the page needs nothing else; the session's token total is left out.
- Gauge is a short bar plus `62%` at the end of the meta line: normal below 80, warn from 80, error from 95 — the TUI's thresholds.
- The chip shows from 80%, first in the chips row, under the chips' existing rules (hidden at a menu or permission prompt, on read-only devices, for shells and exited agents).
- Chip needs a second tap within 3 s ("Compact?"), like Stop — compacting can't be undone.
- It posts `/compact` through the existing reply route — while the agent works it is queued until the turn ends.
## Assumptions
- Usage is only known for Claude Code and Codex, and both accept `/compact`, so a known percentage is enough to offer the chip.
- ⚠ Pasting `/compact` and then Enter runs the command in both agents, rather than sending it as text or stopping at the slash menu. Check by hand (task 4).
- The percentage stays high until the agent reports again, so the chip can linger briefly after compacting.
## Touches
- `crates/octo-protocol/src/messages.rs`, `crates/octo-tui/src/usage.rs` (modify)
- `crates/octo-server/src/web.rs`, `crates/octo-server/src/web/index.html` (modify)
- `docs/agents.md`, `docs/architecture.md` (modify), `docs/decisions/0081-phone-context-gauge.md` (new)
## Risks
- A `/compact` starts no turn octo sees, so later queued prompts wait 5 s after it (ADR 0046) and could then be typed while it is still compacting.
- Page tests are string checks only; the layout and the two-tap chip need a browser.
