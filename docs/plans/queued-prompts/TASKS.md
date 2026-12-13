# Tasks: queued prompts
Status: not started

- [ ] 1. Add wire types and bump the protocol
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs`
  - read: `crates/octo-protocol/src/messages.rs:351-386` (PaneInfo), `:470-500` (ClientMsg), `lib.rs:16`
  - contract: `PaneInfo.queued: Vec<String>` (`#[serde(default)]` like siblings); `ClientMsg::Queue { pane: PaneId, text: String }`, `ClientMsg::ClearQueue { pane: PaneId }`; `PROTOCOL_VERSION = 19`. Fix every `PaneInfo { .. }` literal the compiler flags.
  - done: `cargo build --all-targets`

--- session cut: protocol -> core ---

- [ ] 2. Queue state and delivery on `PaneState`
  - edit: `crates/octo-core/src/term.rs`, `crates/octo-core/src/pane.rs`
  - read: `term.rs:88-140` (Emulator), `pane.rs:25-90` (PaneState, refresh), `pane.rs:146` (send_input), `agent.rs:73-82` (on_input)
  - contract: `Emulator::bracketed_paste(&self) -> bool`; `PaneState` gains `queue: VecDeque<String>`, `enter_at: Option<Instant>`; `PaneState::deliver(&mut self, now: Instant) -> (Option<Vec<u8>>, bool)` returns bytes to write and whether `info` changed. Rules: if `enter_at <= now` → `\r`, clear it; else if head exists, state ∈ {Waiting, Idle}, activity ≠ Permission, no `enter_at`, bracketed paste on → pop head, wrap in `ESC[200~…ESC[201~`, set `enter_at = now + ENTER_DELAY`, `tracker.on_input(now)`, sync `info.queued`. `Exited` → clear queue. Writing stays with the caller (`Pane::send_input`).
  - done: `cargo test -p octo-core pane::`
- [ ] 3. Engine API and delivery points
  - edit: `crates/octo-core/src/engine.rs`
  - read: `engine.rs:690-700` (write), `:1109-1145` (hook), `:1176-1184` (tick), tests `:1601` (`typed_prompt_reaches_the_pane_and_is_not_saved`), `:2029` (`hook_activity_is_published_and_replaced`)
  - contract: `Engine::queue(&self, pane: PaneId, text: String) -> Result<(), CoreError>` (refuse shells/exited/empty text with a `CoreError`), `Engine::clear_queue(&self, pane) -> Result<(), CoreError>`. Call `deliver` in `hook` after activity is set, in `tick` after `refresh`, and in `queue`; send its bytes and publish `PaneUpdated` when changed. Tests: delivered on Stop hook; held on Permission; held while Working; idle agent gets it at once; Enter follows on a later tick; second item waits for the next turn; exit clears.
  - done: `cargo test -p octo-core queue`

--- session cut: core -> server/cli ---

- [ ] 4. Dispatch the new messages
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs`
  - read: `connection.rs:135-170` (Input/Hook arms), `attach.rs:200-260` (hook test pattern)
  - contract: `Queue` → `engine.queue`, `ClearQueue` → `engine.clear_queue`, errors mapped like `Input`. Test: queue while Working, send a Stop hook, see `PaneUpdated` with empty `queued` and the text in a capture.
  - done: `cargo test -p octo-server --test attach queue`
- [ ] 5. `octo send --queue`
  - edit: `crates/octo/src/main.rs`
  - read: `main.rs:87-95` (Cmd::Send), `:255-259` (dispatch), `:697-712` (send)
  - contract: `--queue` sends one `ClientMsg::Queue`; conflicts with `--no-enter` (clap `conflicts_with`).
  - done: `cargo run -p octo -- send --help`

--- session cut: cli -> tui ---

- [ ] 6. Queue from the reply box and the palette
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/commands.rs`
  - read: `app.rs:274-290` (Reply, ReplyKind), `:1672-1800` (open_reply … reply_sent), `commands.rs:6-60`, `:187-240`
  - contract: `open_reply` on a `Working` agent opens `ReplyKind::Queue` instead of refusing; Enter sends `ClientMsg::Queue` and flashes "queued for <name>". Palette: `Command::QueuePrompt` (focused agent → same box), `Command::ClearQueue` (only listed when `queued` non-empty). Tests next to `reply_opens_edits_and_cancels` (`app.rs:4876`); update `reply_is_refused_where_it_cannot_be_given` for the Working case.
  - done: `cargo test -p octo-tui reply_ && cargo test -p octo-tui commands`
- [ ] 7. Show the queue
  - edit: `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/help.rs`
  - read: `view.rs:1214-1240` (sidebar_badges), `:1530-1560` (tile header badges), `:2553` / `:2674` (card badges), `help.rs:19-60`
  - contract: badge `✉N` when `queued` non-empty (sidebar, tile header, overview card); reply box title says "queue for <name>" in queue mode; card shows the next queued text dimmed when there's room. Help row for queueing.
  - done: `cargo test -p octo-tui view && cargo test -p octo-tui help`

## Fresh session
- [ ] 8. Write `docs/decisions/0046-queued-prompts.md` from `git diff` + `PLAN.md`; add `--queue` to the scripting docs if `docs/agents.md`/README list `octo send` flags
  - done: records shipped behavior and deviations from `PLAN.md`; full Verify passes
