Status: done 2026-12-16
# Stop a working agent from the phone
**Goal:** A Stop button on the phone view sends Esc to an agent that is working, so a run going the wrong way can be halted away from the computer.   **ADR:** none yet (extends 0052 reply route; new ADR 0061 at the end)

## Decisions
- Reuse `POST /api/panes/{id}/reply` with `{"since", "key": "stop"}`: same cookie, read-only-device and Tailscale gates (0054, 0055) with no new route.
- Send Esc (0x1b) for every non-shell pane: Claude Code and Codex both stop a turn on Esc; Ctrl-C would clear input or quit Claude Code.
- New `Engine::interrupt(pane, since)`: checks and sends under one pane lock, like `answer_prompt` (`crates/octo-core/src/engine.rs:753-775`). `answer_prompt` only accepts Waiting, so it can't be reused.
- Accepted only while `state == Working` and `state_since == since`. Stale → 409; not working or shell → 422 (via existing `outcome`, `web.rs:959`).
- Page: a Stop button shown only while the pane is working. The first tap arms it ("Confirm stop?", ~3 s), the second tap sends.
- Page only: no Stop action on ntfy pushes (pushes are sent at wait/finish, when there's nothing to stop).
- No protocol change: the web JSON isn't `octo-protocol`, so `PROTOCOL_VERSION` stays 23.

## Assumptions
- ⚠ After Esc, Claude Code fires no Stop hook, so octo may keep showing "working" until heuristics/hooks catch up. The button must tolerate a second 409/422 rather than assume the state changed.
- ⚠ Queued prompts (ADR 0046) are left alone. If the agent goes idle after the interrupt, a queued prompt may be sent. Record it in the ADR; don't change queue behaviour here.
- Custom (non-Claude/Codex) agent profiles also get Esc; that's harmless if they ignore it.

## Touches
- `crates/octo-core/src/engine.rs` (modify: `interrupt` + tests)
- `crates/octo-server/src/web.rs` (modify: `reply_to` key branch, `Act` dispatch, tests)
- `crates/octo-server/src/web/index.html` (modify: Stop button, arm/confirm, visibility)
- `docs/decisions/0061-phone-stop.md` (new), `docs/decisions/0052-phone-reply.md` (link forward)

## Risks
- The page's JavaScript isn't exercised by tests (ADR 0059 says so too); only `PAGE.contains(...)` checks. Try it on a real phone.
- Esc while Claude Code shows its own dialog mid-turn could dismiss that dialog instead of stopping the turn. Acceptable: the state would then be Waiting, not Working, so the gate refuses.
