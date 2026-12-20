# Tasks: Sidebar mascot
Status: not started

- [ ] 1. Add the pure mascot module
  - edit: `crates/octo-tui/src/mascot.rs` (new), `crates/octo-tui/src/lib.rs` (add `mod mascot;` near `mod logo;`, lib.rs:18) | read: `crates/octo-tui/src/logo.rs:1-86` (pose data, blink consts, `lines`, gradient), `crates/octo-tui/src/theme.rs:110-125` (`logo_color`), `crates/octo-tui/src/view.rs:358-380` (`state_glyph`, `sidebar_glyph`)
  - contract: `pub enum Arm { Idle, Working, Waiting, Ok, Failed }`; `pub const WIDTH: u16; pub const HEIGHT: u16;` (≤20 × ≤5); `pub const MAX_ARMS: usize = 8;` `pub fn lines(arms: &[Arm], extra: usize, frame: usize, animate: bool, theme: &Theme) -> Vec<Line<'static>>` — `extra > 0` appends `+N`; `arms` longer than 8 is cut; returns exactly `HEIGHT` lines, each ≤ `WIDTH` cols
  - contract: `pub fn arm(state: AgentState, needs_attention: bool) -> Arm` — Starting→Idle; Exited code 0→Ok, else Failed; needs_attention wins over the state
  - tests: every pose fits WIDTH/HEIGHT; each `Arm` has a distinct pose shape (not only color); working arms change between frames, idle/exited don't; `animate=false` gives the frame-0 pose; `+N` shown only when extra>0; head blinks like the logo
  - done: `cargo test -p octo-tui mascot`

- [ ] 2. Find room for the mascot below the sidebar rows
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1176-1230` (`sidebar_rows`, `with_trees`)
  - contract: `fn mascot_area(rows: &[(SidebarRow, Rect)], inner: Rect) -> Option<Rect>` — `Some` only if free rows below the last row ≥ `mascot::HEIGHT + 1` and `inner.width ≥ mascot::WIDTH`; the rect is bottom-aligned and centered horizontally; computed after `with_trees`, so trees win
  - done: `cargo test -p octo-tui mascot_area`

- [ ] 3. Draw it in `draw_sidebar` (after: 1, 2)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1012-1072` (`draw_sidebar`), `view.rs:1074` (`draw_rail`, stays untouched)
  - contract: arms from `app.sidebar_order()` mapped through `app.panes` with `mascot::arm(info.state, info.needs_attention())`; first 8 become arms, the rest `extra`; nothing drawn with 0 panes; uses `app.frame` and `app.animations`
  - tests (TestBackend, helpers `screen` view.rs:4330, `sidebar_line` view.rs:6308): shows with 2 agents on a tall screen; hidden when entries fill the sidebar; hidden in the rail; a waiting agent's arm uses `theme.waiting`; 10 agents show `+2`
  - done: `cargo test -p octo-tui sidebar`

--- session end: run Verify ---
- done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`

## Fresh session
- [ ] 4. Write `docs/decisions/0084-sidebar-mascot.md` from `git diff` + `PLAN.md`; add a line to README "Watching agents" features and mention `animations` freezes it in the config comment
  - done: records shipped behavior and deviations from `PLAN.md`
