# Tasks: state pulse and context gauge
Status: not started

- [ ] 1. Add `usage::gauge`
  - edit: `crates/octo-tui/src/usage.rs` | read: `crates/octo-tui/src/usage.rs:11-56` (tokens, compact, width), tests from `:58`
  - contract: `pub fn gauge(u: &TokenUsage, room: usize, theme: &Theme) -> Vec<Span<'static>>`: 5 cells `▰`/`▱`, then " " + `compact(u, room - 6, theme)`. Filled = ceil(pct × 5 / 100), clamped to 0..=5, at least 1 if context > 0. If there's no window, or room < 6 + the width of the percent, return `compact(u, room, theme)`. Result width ≤ room.
  - done: `cargo test -p octo-tui usage::`

- [ ] 2. Use the gauge in sidebar line 2 (after: 1)
  - edit: `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/view.rs:1409-1442`
  - contract: `sidebar_line2` calls `usage::gauge` in place of `usage::compact`. Status text and padding math stay the same.
  - done: `cargo test -p octo-tui sidebar` (update the expected strings that change; add `sidebar_shows_a_context_gauge`)

- [ ] 3. Show the gauge on overview cards (after: 1)
  - edit: `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/view.rs:2941-2961`
  - contract: in `draw_card`, append the gauge to `stats` only if `stats.width() + gauge + 1 <= room`, after changes and PR are placed (it drops first).
  - done: `cargo test -p octo-tui overview` (add `cards_show_the_context_gauge`, `card_gauge_drops_before_changes`)

- [ ] 4. Add the `animations` config key
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `crates/octo-tui/src/lib.rs` | read: `config.rs:23-25,95,121,334,559-581`; `main.rs:450`; `lib.rs:64-80,151`; `app.rs:683`
  - contract: `Config.animations: bool` (default true, raw `Option<bool>`) → `TuiOptions.animations` → `App.animations: bool` (field next to `nerd_font`, default true in `App::new`).
  - done: `cargo test -p octo config` (default and `animations = false` cases)

--- session cut: data/config -> pulse ---

- [ ] 5. Store and trigger the pulse (after: 4)
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:547-574` (PaneEntry), `app.rs:1119-1135` (update), `app.rs:641,982` (frame, tick), test helper `app.rs:5423`
  - contract: `pub enum PulseKind { Waiting, Done, Failed }`; `pub struct Pulse { pub kind: PulseKind, pub start: usize }`; `PaneEntry.pulse: Option<Pulse>` (None in `new`). `pub const PULSE_FRAMES: usize = 12`. `fn pulse_for(old: AgentState, new: AgentState) -> Option<PulseKind>` (None when the state is unchanged). `PaneEntry::pulse_amount(&self, frame: usize) -> Option<(PulseKind, f32)>` returns None once `frame - start >= PULSE_FRAMES`. `update` sets the pulse before the focus early return, only if `self.animations`.
  - done: `cargo test -p octo-tui pulse` (tests: waiting pulses, idle from working pulses ok, exit code 1 pulses error, upsert doesn't pulse, animations off doesn't pulse, the pulse expires after 12 ticks)

- [ ] 6. Draw the pulse on the sidebar row and rail (after: 5)
  - edit: `crates/octo-tui/src/view.rs`, `crates/octo-tui/src/theme.rs` | read: `view.rs:1290-1339` (sidebar_entry), `view.rs:874-921,1144` (rail), `theme.rs:87-125` (lerp, tint)
  - contract: `Theme::pulse_color(&self, kind: PulseKind) -> Color` (waiting/ok/error). `fn pulse_style(app, entry) -> Style`: bg = `tint(color, amount)`; without RGB, REVERSED when `(frame - start) / 3` is even. Applied to every line of the sidebar entry and to the rail glyph cell.
  - done: `cargo test -p octo-tui pulse` (add `sidebar_row_glows_when_an_agent_starts_waiting` checking the buffer bg, plus a default-theme REVERSED case)

- [ ] 7. Draw the pulse on the card border and pane header (after: 6)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:2904-2921` (card border), `view.rs:1524-1600` (draw_pane header)
  - contract: card: not selected and pulsing → border fg = the pulse color, `BorderType::Thick`. Header: the same bg as `pulse_style` across the header row.
  - done: `cargo test -p octo-tui pulse` (add `card_border_pulses`, `pane_header_pulses`)

## Fresh session
- [ ] 8. Document it
  - edit: `README.md` (config block near `:240`: `animations = true`; Features: context gauge), new `docs/decisions/0068-state-pulse-and-context-gauge.md` from `git diff` + `PLAN.md`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`, then try it by hand in `cargo run -p octo -- --session pulse`
