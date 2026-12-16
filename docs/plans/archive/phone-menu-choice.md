Status: done 2026-12-16
# Phone menu choice
**Goal:** When an agent shows a numbered selection menu (Claude Code questions, plan approval, permissions; Codex approvals), the phone page lists its options as labelled buttons and a tap picks one.   **ADR:** amends [0052](../../decisions/0052-phone-reply.md); new 0057 at the end.

## Decisions
- Detect from the visible screen (`Emulator::text(false)`), not hooks: Claude Code reports question/plan menus as ordinary Notification/Stop, so only the screen knows they're there.
- Detector is a pure fn in `octo-core/src/prompt.rs` beside `codex_approval`, tested on text fixtures.
- Computed **on demand** under the pane lock (`Engine::menu`), like `capture`/`styled_tail`. `PaneInfo` stays the same, so `PROTOCOL_VERSION` stays the same. No new background scan.
- Stale guard = menu id (hash of the option labels, cursor excluded), checked again under the lock before typing. This replaces `state_since` for menus and fixes ADR 0052's "second prompt gets the first's key".
- Pick by **digit** (`b'1'..=b'9'`), the same as `answer_prompt` today. Options above 9 are listed but refused (422). Rejected: arrows+Enter, because DECCKM cursor-key mode isn't exposed by `term.rs` and digits already work for both agents.
- Cancel = Esc, through the same call (`n: None`).
- Page: a detected menu wins over the 1/2/3/Deny keys. Those keys stay as the fallback for a permission prompt with no detected menu. An option whose label starts with "Type something" or "Other" picks it, then shows the text box.
- `Menu`/`MenuOption` re-exported from `octo-core` (`prompt` stays private); `octo-server` already depends on core.

## Assumptions
- ⚠ Claude Code's menus look like `❯ 1. Label`, with unmarked `  2. Label` rows, indented description/continuation rows and a footer (`Enter to select · ↑/↓ to navigate · Esc to cancel`). The fixtures are written from memory: **replace them with real captures** (`octo capture`) before calling it done.
- ⚠ A digit picks the option right away in Claude Code's select menus (true for permission prompts; unverified for AskUserQuestion and plan approval).
- Multi-select menus (checkboxes + Submit tab) are out of scope: the detector returns `None` when it sees `[ ]`/`[✓]`/`☐`/`☒` rows.
- Read-only devices see `menu` in `/api/status` (it's already on the screen tail); only writers can choose.

## Touches
- `crates/octo-core/src/prompt.rs` (modify), `crates/octo-core/tests/fixtures/claude/*.txt` (new), `crates/octo-core/src/lib.rs`, `crates/octo-core/src/engine.rs`
- `crates/octo-server/src/web.rs`, `crates/octo-server/src/web/index.html`
- `docs/agents.md`, `docs/decisions/0057-phone-menu-choice.md` (new)

## Risks
- False positives: a numbered list in an agent's output. Guard: the cursor marker must sit on exactly one option row, and the block must be in the bottom 12 rows with only footer/blank rows under it.
- The queue can still paste text into a detected menu (only `Permission` blocks it, `pane.rs` `deliver`). Not changed here; the page just hides the text box while a menu is shown. Note it in the ADR.
- `/api/status` now takes each waiting pane's lock once more per 2 s poll: cheap, but it scans the screen text each time.
