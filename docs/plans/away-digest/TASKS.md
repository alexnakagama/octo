# Tasks: while you were away
Status: not started

- [ ] 1. Add protocol types and the Welcome field, and bump the protocol version
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` | read: `messages.rs:50-60`, `messages.rs:152-200`, `messages.rs:375-410`, `messages.rs:697-710`, `lib.rs:17`
  - contract: `pub struct AwayDigest { pub since: u64, pub away_ms: u64, pub panes: Vec<AwayPane> }`; `pub struct AwayPane { pub id: PaneId, pub turns: u32, pub waiting: bool, pub exited: bool, pub files: Vec<String> /* newest first, ≤8 */, pub files_total: u32, pub pr: Option<PrChange> }`; `pub struct PrChange { pub before: Option<PrStatus>, pub after: PrStatus }`; `ServerMsg::Welcome { …, away: Option<AwayDigest> }`; `PROTOCOL_VERSION = 30`
  - done: `cargo test -p octo-protocol`

- [ ] 2. Write the pure away log in the server
  - edit: `crates/octo-server/src/away.rs` (new), `crates/octo-server/src/lib.rs` (mod decl) | read: `crates/octo-server/src/notify.rs:140-160`, `crates/octo-core/src/pane.rs:121-127`
  - contract: `pub(crate) struct AwayLog`; `start(&mut self, now_ms: u64, panes: &[PaneInfo])` saves `since` and the PR status of each pane; `observe(&mut self, info: &PaneInfo)` adds 1 to `turns` on Working→Waiting|Idle (it is a no-op unless started); `take(&mut self, now_ms: u64, panes: &[PaneInfo]) -> Option<AwayDigest>` returns `None` if not started or if no pane changed, then resets. A pane only listed because it is waiting must have `state_since >= since`.
  - done: `cargo test -p octo-server away::`

- [ ] 3. Connect the log to attach and detach, and to the event loop (after: 2)
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/src/lib.rs` | read: `connection.rs:90-100`, `connection.rs:124-140`, `connection.rs:141-150`, `lib.rs:120-130`, `lib.rs:180-186`, `lib.rs:426-450`
  - contract: a shared `Presence { count: Arc<AtomicUsize>, log: Arc<Mutex<AwayLog>> }`. `AttachGuard::new` takes the digest when the count goes 0→1, and `Drop` calls `start` when it goes 1→0, both under `sync::lock(&log)`. `welcome(engine, away)` passes the digest on. `notify_while_detached` also calls `log.observe` on `PaneAdded` and `PaneUpdated`.
  - done: `cargo test -p octo-server --test attach away_digest` (new tests: the digest appears after a detach and reattach in which a pane finished a turn; it is `None` on the first attach and for a second concurrent client)

--- session cut: server -> client/tui ---

- [ ] 4. Pass `away` through the client's `Welcome`
  - edit: `crates/octo-client/src/lib.rs` | read: `crates/octo-client/src/lib.rs:36-70`
  - contract: `pub struct Welcome { …, pub away: Option<AwayDigest> }`
  - done: `cargo build -p octo-client`

- [ ] 5. Build digest rows in the TUI (pure)
  - edit: `crates/octo-tui/src/away.rs` (new), `crates/octo-tui/src/lib.rs` (mod) | read: `crates/octo-tui/src/files.rs:13-40`
  - contract: `pub struct AwayRow { pub pane: PaneId, pub name: String, pub lines: Vec<String> }` and `pub fn rows(d: &AwayDigest, panes: &[PaneInfo]) -> Vec<AwayRow>`. Waiting rows come first, then exited, then the rest. Example lines: "waiting 12m: <activity text>", "exited (code 1)", "3 turns · 14 files: a.rs, b.rs, …" and "PR #7 checks ✓→✗ / merged". Rows for panes that no longer exist are dropped.
  - done: `cargo test -p octo-tui away::`

- [ ] 6. Add the option and the away mode to the app (after: 4, 5)
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/lib.rs`, `crates/octo-tui/src/commands.rs` | read: `app.rs:139-165`, `app.rs:1895-1935`, `app.rs:2590-2600`, `lib.rs:80-90`, `lib.rs:150-160`, `commands.rs:160-250`
  - contract: `Options.away_digest_min: u32`. `App.away: Option<AwayDigest>` is kept for the session. At startup the app enters `Mode::Away { selected: 0 }` if `away_ms >= min*60_000`, `min > 0` and there are rows. `on_key_away` handles j/k/↑/↓, Enter (focus that pane and close) and Esc/q (close). A new `Command::Away` "While you were away" reopens it, or flashes "nothing new" if there are no rows.
  - done: `cargo test -p octo-tui app::tests::away`

- [ ] 7. Draw the away overlay (after: 6)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:255-270`, `view.rs:650-665`, `view.rs:830-840`, `view.rs:881-890`, `view.rs:3159-3230`
  - contract: `fn draw_away(f, app, selected)` uses `overlay_block` over `Clear`, with the title "While you were away · <age>" and the hint row "Enter go · Esc close". Each row has the profile icon, the name, and its lines dimmed.
  - done: `cargo test -p octo-tui view::tests::draws_the_away_digest`

- [ ] 8. Add the config key and pass it to the TUI (after: 6)
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs` | read: `config.rs:30-45`, `config.rs:100-140`, `config.rs:355-365`, `main.rs:478-490`
  - contract: `away_digest_min = 5` (u32, `0` turns it off), parsed as `Option<u32>` with 5 as the default
  - done: `cargo test -p octo config`

## Fresh session
- [ ] 9. Write `docs/decisions/0078-away-digest.md` from `git diff` and `PLAN.md`, and update the README (Features, the config block, the palette)
  - done: the ADR records the behaviour that shipped and any deviations from the plan, and Verify passes
