Status: done 2026-12-16
# Phone: full-screen agent view with quick-reply chips
**Goal:** Tapping an agent card on the phone view opens it full screen (back header, terminal tail, reply box pinned above the keyboard), replacing the inline expand; one-tap quick-reply chips sit above the reply box.
**ADR:** builds on `docs/decisions/0052-phone-reply.md`, `0057-phone-menu-choice.md`, `0062-phone-spawn.md`; new ADR 0063 at the end.

## Decisions
- Full view = the existing row turned into a fixed full-screen layer (`.pane.open`), not a separate detail DOM — reuses `newRow`/`addReply`/`loadTail`/`addDiff` wiring as is. (Rejected: a second detail view duplicating row logic.)
- Opening pushes a history entry (`#pane=<id>`), so the phone's back button/gesture closes it; `popstate` closes; the existing deep link opens it.
- Keyboard: size the layer from `window.visualViewport` (CSS var `--vh`), so the reply box stays visible when the keyboard opens.
- Chips send immediately as `{ text }` through the existing `post()` → `reply_to` text path (queued like a typed reply).
- Chips come from `[web] quick_replies` in config.toml, default `["continue", "yes", "run the tests", "commit"]`; `[]` hides them. Sent in the status JSON as `quick_replies`, only when replies are allowed for that request (empty list otherwise).
- Validation at config load: ≤ 8 entries, each 1–40 chars after trim, no control characters; otherwise a config error.
- Chips are hidden while the pane shows a menu (menu buttons already cover that case) and while a send is in flight (disabled).

## Assumptions
- `engine.queue(pane, text)` submits the text with Enter, same as the reply box (web.rs:945-975).
- ⚠ No protocol change: `WebConfig` and the status JSON are server/web only; `PROTOCOL_VERSION` untouched.
- ⚠ `Gates` is `Copy`; quick replies travel as an `Arc<[String]>` beside it, not inside it.

## Touches
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs` (modify)
- `crates/octo-server/src/web.rs` (modify), `crates/octo-server/src/web/index.html` (modify)
- `README.md`, `docs/decisions/0063-phone-agent-view.md` (new)

## Risks
- iOS Safari: `visualViewport` + `position: fixed` can jitter when the keyboard opens; test on a real phone.
- Live SSE re-renders (`render`) must not reorder or rebuild the open row, or the reply text/scroll is lost.
- Page tests are string greps over `PAGE`; keep `page_never_parses_text_as_markup` passing (no `innerHTML`).
