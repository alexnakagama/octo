# Tasks: phone full-screen agent view + quick replies
Status: not started

- [ ] 1. Add `quick_replies` to the `[web]` config
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `crates/octo-server/src/web.rs` (WebConfig only)
  - read: `crates/octo/src/config.rs:56-80` (Web + Default), `:143-152` (RawWeb), `:359-376` (parse_web), `:434-470` (tests); `crates/octo/src/main.rs:514-521`; `crates/octo-server/src/web.rs:121-137` (WebConfig)
  - contract: `Web.quick_replies: Vec<String>` (default 4 phrases); `RawWeb.quick_replies: Option<Vec<String>>`; `WebConfig.quick_replies: Vec<String>`; parse_web errors on >8, empty/blank, >40 chars, control chars; fix `control()` helper at web.rs:1556-1571
  - done: `cargo test -p octo config`

- [ ] 2. Send `quick_replies` in the status JSON (after: 1)
  - edit: `crates/octo-server/src/web.rs`
  - read: `web.rs:139-146` (Gates), `:310-345` (start → gates), `:378`, `:428`, `:473-500` (stream_events), `:787-811` (status_json), `:1111-1165` (Route::Events, answer, Route::Status)
  - contract: `status_json(engine, reply, spawn, quick: &[String], now_ms) -> Value` adds `"quick_replies"`: the list when `reply`, else `[]`; carry `Arc<[String]>` from WebConfig next to `gates` to both `/api/status` and `/api/events`
  - done: `cargo test -p octo-server status_` (add `status_offers_quick_replies_only_with_reply`, modelled on `status_offers_spawn_only_when_on` web.rs:1868)

--- session cut: server -> page ---

- [ ] 3. Turn the expanded row into a full-screen view
  - edit: `crates/octo-server/src/web/index.html`
  - read: CSS `index.html:45-131`; `newRow` 223-251; `showReply` 392-400; `render` 557-594; `openRow` 633-636; `openLinked` 711-719
  - contract: head click → `openView(row)` adds `.open` (fixed, inset 0, flex column: header with `‹` back + name/state, `pre` flex:1, `.tools`/`.reply` at bottom), `body.viewing` hides list/header/new-agent; `history.pushState` with `#pane=<id>`; `popstate` and Escape → `closeView()`; only one open row; `render` leaves the open row's DOM in place; tail polling/loadTail only while open
  - done: `cargo test -p octo-server page_` (update `page_opens_the_linked_pane` web.rs:2520; add `page_closes_the_view_on_back` grepping `popstate`)

- [ ] 4. Keep the reply box above the keyboard and follow the tail (after: 3)
  - edit: `crates/octo-server/src/web/index.html`
  - read: `loadTail` 486-509; `addReply` 309-349
  - contract: `visualViewport` resize/scroll → set `--vh` on `.pane.open` (fallback `100dvh`); `pre` sticks to bottom unless the user scrolled up, then a `↓ new output` button jumps back; `env(safe-area-inset-bottom)` padding on the reply bar
  - done: `cargo test -p octo-server page_` (add `page_tracks_the_visual_viewport`)

- [ ] 5. Render quick-reply chips above the reply box (after: 2, 4)
  - edit: `crates/octo-server/src/web/index.html`
  - read: `addReply` 309-349; `post` 408-442; `fillRow` 511-547; `setSending` (grep `function setSending`)
  - contract: `.chips` row (horizontal scroll, pill buttons, 44px min height) built with `el()`/`setText` from `status.quick_replies`; tap → `post(id, row, { text })`; hidden when list empty, `!row.canReply`, or `row.menu` set; disabled during send; rebuilt only when the list changes
  - done: `cargo test -p octo-server page_` (add `page_sends_quick_replies` grepping `quick_replies`; `page_never_parses_text_as_markup` still passes)

- [ ] 6. Try it on a real phone
  - contract: `[web] enabled/reply = true` in a test config; `cargo run -p octo -- --session phoneview`; open on phone: tap card → full view, back gesture closes, keyboard keeps reply visible, chip sends, menu hides chips, diff opens inside the view; then `octo --session phoneview kill-server`
  - done: checked on Android Chrome and/or iOS Safari; note results in this file

## Fresh session
- [ ] 7. Document: README `[web]` block (README.md:255-262) gets `quick_replies`; reply prose (330-343) mentions the full view and chips
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
- [ ] 8. Write `docs/decisions/0063-phone-agent-view.md` from `git diff` + `PLAN.md`; link it in `docs/architecture.md` ADR list
  - done: records shipped behavior and deviations from `PLAN.md`
