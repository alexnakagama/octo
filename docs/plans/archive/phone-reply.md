Status: done 2026-12-14
# Reply from the phone view
**Goal:** On the home LAN, the phone page can answer a waiting agent: send a line of text, or press 1/2/3/deny on a permission prompt. Off unless `[web] reply = true`.
**ADR:** amends `docs/decisions/0051-phone-view.md` (read-only) and reuses `0029-overview-reply.md`; new ADR 0052 is written at the end.

## Decisions
- One route `POST /api/panes/<id>/reply?t=<token>`, JSON body `{"since": <ms>, "text": "..."}` or `{"since": <ms>, "key": "1"|"2"|"3"|"deny"}`. Still hand-rolled HTTP, no new dependency.
- Text goes through `Engine::queue` (engine.rs:1191). It already pastes with ESC stripped, presses Enter after 250 ms, waits for the turn and skips permission prompts (pane.rs:149-184), so there's no second copy of the TUI's paste logic.
- Keys go through a new `Engine::answer_prompt`, which checks Waiting + Permission + `state_since` under the pane lock (ADR 0002 spirit), then writes one byte (`1`/`2`/`3`/ESC).
- Stale guard: the page sends the `state_since` it showed. A mismatch gets 409 and sends nothing (ADR 0029 "has moved on").
- CSRF guard: POST must carry `X-Octo-Reply: 1`. A cross-site form can't set it without a preflight, and octo never answers OPTIONS.
- Body limit 4 KiB and `Content-Length` required (411/413 → reuse 400). Head limit stays 8 KiB.
- `reply` is config-only (no palette toggle, no protocol change). `status_json` gains `"reply": bool` so the page shows the box only when it's on.
- Answers: 204 sent, 403 bad token or missing header, 404 unknown pane or reply off, 409 stale, 422 refused (plain-text reason, e.g. "a shell has no turns").

## Assumptions
- Home LAN only. The token-in-URL + plain HTTP risk from ADR 0051 now covers write access; the docs say so plainly. ⚠
- No runtime toggle; changing `reply` needs `octo kill-server`, like the rest of `[web]`.
- Text replies to a Working agent are queued (same as TUI `ReplyKind::Queue`, app.rs:1701-1730) rather than refused.
- Multi-line text is allowed (bracketed paste keeps it one message).

## Touches
- `crates/octo-core/src/engine.rs` (modify)
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs` (modify)
- `crates/octo-server/src/web.rs`, `crates/octo-server/src/web/index.html` (modify)
- `crates/octo-server/tests/attach.rs` (modify)
- `README.md`, `docs/agents.md`, `docs/architecture.md`, `docs/decisions/0052-phone-reply.md` (docs)

## Risks
- `serve` reads only the head (web.rs:201-226). The body may arrive in the same chunk as the head or later; both cases need tests.
- Between the page's poll and the tap, a new permission prompt with the same `state_since` is unlikely but possible. `activity` text could join the check if that turns out to matter.
- Anyone on the LAN who sees the URL (screenshot, shared screen, browser sync) can now type into agents, i.e. run commands. ⚠
