Status: done 2026-12-16
# Push action buttons
**Goal:** A waiting agent's ntfy push carries up to 3 buttons (Allow/Deny or menu options) that answer it from the notification, with no need to open the page.
**ADR:** extends `docs/decisions/0058-push-notifications.md`, `0052-phone-reply.md`, `0057-phone-menu-choice.md`; new ADR 0060 at the end.

## Decisions
- Opt-in `[push] actions = true` (default false). Buttons are added only if the phone view is served (`WebStatus.url`) and `WebStatus.reply` is true.
- Buttons: a detected menu wins, giving options 1–3 as `Choose { menu id, n }`. Otherwise a permission prompt gives Allow (`'1'`) and Deny (Esc). Anything else gets no buttons.
- Labels are the menu's real text: printable ASCII only, without `,;"'`, cut to 40 chars, falling back to the digit. They go in an ntfy `Actions` header.
- Credential: one 128-bit random token per button. The buttons of one push form a group, and using any button consumes the whole group (single use). The group expires 30 min after it is made. The token is kept in memory only, so a daemon restart voids it.
- Route `POST /api/act/<token>`: no cookie and no body. It needs `X-Octo-Reply: 1` (sent through ntfy `headers.X-Octo-Reply=1`) and `[web] reply`. The token goes in the path, so no general query parser is needed.
- Staleness is the engine's existing check: `answer_prompt` compares `since`, and `choose` compares the menu id. Stale → 409, unknown/used/expired token → 403, reply off → 404.
- One store, `Arc<Mutex<Actions>>`, is created in `lib.rs` and shared by `WebControl` (to redeem) and `push_when_waiting` (to mint). It is cleared when the page is turned off.
- Rejected: reusing the device cookie. The ntfy app doesn't hold the browser's cookie.

## Assumptions
- ⚠ The ntfy Android app sends `http` actions from the phone, so the phone must reach the daemon (Tailscale). iOS support for `http` actions is unverified.
- ⚠ The `Actions` header syntax is `http, <label>, <url>, method=POST, headers.X-Octo-Reply=1, clear=true`, separated by `; `. Check it against the ntfy docs before task 5.
- Labels and the page address pass through the ntfy server. This amends ADR 0058's "no screen text" rule, and only when opted in.
- No `PROTOCOL_VERSION` change: no postcard type changes.

## Touches
- `crates/octo-server/src/web/actions.rs` (new), `crates/octo-server/src/web.rs`, `crates/octo-server/src/push.rs`, `crates/octo-server/src/lib.rs` (modify)
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `crates/octo-server/tests/attach.rs` (modify)
- `README.md`, `docs/decisions/0060-push-actions.md` (new), `0058` status line

## Risks
- The token sits in ntfy's message store until it expires. Anyone who can read the topic can answer, but only within 30 min, once, and only the wait it was minted for.
- `parse_head` currently requires a body only for `Reply`. The new route must accept a missing or zero `Content-Length` without loosening `Reply`.
- `push_later` calls `engine.menu` once, at send time. If the menu changes later, the buttons go stale and get 409. That is correct, but the user sees only ntfy's error toast.
