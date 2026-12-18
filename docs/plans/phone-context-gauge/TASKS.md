# Tasks: phone context gauge
Status: not started

- [ ] 1. Move the percentage into `octo-protocol`
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-tui/src/usage.rs` | read: `messages.rs:334-348`, `usage.rs:25-92`, `usage.rs:183-200`
  - contract: `impl TokenUsage { pub fn percent(&self) -> Option<u128> }` — `used_percent` wins; `None` without a window or with window 0
  - remove `usage::percent`, switch its 2 callers and 1 test; add `token_usage_percent` in `messages.rs` tests
  - done: `cargo test -p octo-protocol token_usage_percent && cargo test -p octo-tui usage`

--- session cut: protocol -> web ---

- [ ] 2. Add `context` to each pane in the status
  - edit: `crates/octo-server/src/web.rs` | read: `web.rs:885-918`, `web.rs:1992-2000`
  - contract: `fn context_json(usage: Option<&TokenUsage>) -> Value` — a number, or `null` when unknown; `pane_json` sets `"context"`
  - test `status_has_the_context_percentage`: reported, computed, unknown, no usage
  - done: `cargo test -p octo-server status_has_the_context_percentage`

- [ ] 3. Draw the gauge and the `/compact` chip
  - edit: `crates/octo-server/src/web/index.html`, `crates/octo-server/src/web.rs` (tests) | read: `index.html:83-89`, `:138-141`, `:322-355`, `:486-540`, `:638-653`, `:726-746`, `:851-868`, `web.rs:2782-2786`
  - contract: the meta line holds the text plus `row.gauge` (bar and `N%`), hidden when `pane.context` is null; bar width capped at 100%; classes `warn` from 80, `full` from 95; add `--warn` to `:root`
  - contract: `fillChips(id, row, phrases, compact)` — `compact` is `pane.context >= 80` and is part of `chipsKey`; leave out a configured `/compact` phrase while it shows
  - contract: first tap shows "Compact?" for 3 s, second calls `post(id, row, { text: "/compact" })`; a rebuild, a send or closing the view clears the timer
  - build with `el`/`setText` only; give the gauge an `aria-label` such as "context 62% full"
  - test `page_shows_the_context_gauge`: checks for `pane.context`, `"/compact"` and `Compact?`
  - done: `cargo test -p octo-server page_`

- [ ] 4. Try it in a browser with an isolated session (after: 3)
  - run: `cargo run -p octo -- --session gauge`; stop it with `octo --session gauge kill-server`
  - check: gauge on a 390px-wide row with a long branch name; colors at 80 and 95; chip expiry; `/compact` really runs in Claude Code and Codex, idle and queued
  - done: results noted for the ADR, including anything not tried; then run Verify from `CLAUDE.md`

## Fresh session
- [ ] 5. Write `docs/decisions/0081-phone-context-gauge.md` from `git diff` + `PLAN.md`; link it in `docs/architecture.md:41-48`; mention the gauge and chip in the `[web]` notes of `docs/agents.md:653-668`; move this folder's plan to `docs/plans/archive/`
  - done: records shipped behavior, what was checked by hand, and deviations from `PLAN.md`
