# Tasks: waiting notifications
Status: not started

- [ ] 1. Add the `notify` module: style enum, parsing, byte encoding
  - edit: `crates/octo-tui/src/notify.rs` (new), `crates/octo-tui/src/lib.rs:4-8` (add `mod notify;`, `pub use notify::NotifyStyle;`)
  - contract: `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub enum NotifyStyle { Off, Bell, Osc9, #[default] Osc777 }` plus `impl FromStr` (Err = `String`) accepting `off|bell|osc9|osc777` in any case. Use `FromStr`, not `clap::ValueEnum`, so octo-tui doesn't depend on clap; clap parses through `FromStr`
  - contract: `pub fn encode(style: NotifyStyle, title: &str, body: &str) -> Vec<u8>`. Off → empty; Bell → `\x07`; Osc9 → `\x07\x1b]9;{body}\x1b\\`; Osc777 → `\x07\x1b]777;notify;{title};{body}\x1b\\`. Title and body are cleaned first: characters < 0x20, 0x7f and `;` are dropped
  - done: `cargo test -p octo-tui notify::`

- [ ] 2. Have `App` emit `Action::Notify` when an unfocused pane starts waiting
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:23-27` (Action), `:47-61` (App fields), `:114-116` (set_flash), `:146-148` (take_actions), `:166-172` (PaneUpdated arm), `:459-480` (test helpers), `:535-546` (example test)
  - contract: new variant `Action::Notify { title: String, body: String }`. New field `notified: HashMap<PaneId, Instant>`. In the `PaneUpdated` arm: `was = e.info.state`; after updating, if `!was.needs_attention() && info.state.needs_attention() && Some(id) != self.focused`, and the cooldown (`const NOTIFY_COOLDOWN: Duration = 10 s`) has passed for that pane, push `Notify { title: "octo", body: "<name> is waiting" }` to `self.queued` and call `set_flash` with the same body. `remove()` drops the pane from `notified`
  - tests: `unfocused_pane_turning_waiting_notifies`, `focused_pane_does_not_notify`, `waiting_to_waiting_does_not_notify`, `repeat_within_cooldown_is_suppressed`, `attach_with_waiting_panes_does_not_notify` (Welcome/`Panes` with Waiting → `take_actions()` has no Notify)
  - done: `cargo test -p octo-tui notif`

- [ ] 3. Run `Action::Notify` in the TUI loop and add the `--notify` CLI option
  - edit: `crates/octo-tui/src/lib.rs` (`TuiOptions` at :33-36 gets `pub notify: NotifyStyle`; match arm next to :140-141 writes `notify::encode(opts.notify, &title, &body)` to `io::stdout()`, then flushes, skipping empty output), `crates/octo/src/main.rs` (global arg on `Cli` at :19-31: `#[arg(long, global = true, env = "OCTO_NOTIFY", default_value = "osc777")] notify: NotifyStyle`; pass it to `attach` at :133 / `TuiOptions` at :139)
  - contract: `octo --notify bell` and `OCTO_NOTIFY=off octo` parse; a bad value is a clap error
  - done: `cargo build && cargo run -p octo -- --notify nope ls` (must fail with a clap error) `&& cargo clippy --all-targets -- -D warnings`

- [ ] 4. Try it by hand
  - run `cargo run -p octo -- --session notif`, start two `shell` panes, focus the first, and in the second run `sleep 3; octo hook waiting` before switching back to the first. Expect a desktop notification and a flash. Afterwards: `cargo run -p octo -- --session notif kill-server`
  - done: notification seen (or the reason it wasn't is noted here)

## Fresh session
- [ ] 5. Document it
  - edit: `docs/agents.md` (new "Notifications" section: trigger, the 10 s cooldown, styles, `OCTO_NOTIFY`, tmux `allow-passthrough`), `docs/architecture.md` (Agent state paragraph: the client notifies on the transition to Waiting; "Known limits": nothing notifies while detached)
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
