# Tasks: Copy text from a pane
Status: not started

- [ ] 1. Add the selection model
  - edit: `crates/octo-tui/src/select.rs` (new), `crates/octo-tui/src/lib.rs` (mod only) | read: `crates/octo-tui/src/mirror.rs:45-85`
  - contract: `Selection::new(pane: PaneId, screen: vt100::Screen, origin: (u16, u16), col: u16, row: u16) -> Self`; `origin` is the terminal area's top-left on screen
  - contract: `drag_to(&mut self, col: u16, row: u16)` — screen coordinates, clamped to the pane; records which edge was passed
  - contract: `scroll_by(&mut self, delta: isize)`, `autoscroll(&mut self)` — move the view and the selection's end
  - contract: `screen(&self) -> &vt100::Screen`, `contains(&self, col: u16, row: u16) -> bool` (visible cells), `text(&self) -> Option<String>` (`None` if never dragged or blank)
  - tests: backwards drag, wrapped row, wide char at both ends, longer than the screen, clamped outside the pane
  - done: `cargo test -p octo-tui select`
- [ ] 2. Draw selected cells
  - edit: `crates/octo-tui/src/widget.rs`, `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/widget.rs:9-72`, `crates/octo-tui/src/view.rs:774-790`
  - contract: `TermView::selection(self, sel: Option<&'a Selection>) -> Self` — toggles `REVERSED`, so inverse text still shows
  - contract: `App.selection: Option<Selection>`; its pane draws `Selection::screen()` with the cursor hidden
  - done: `cargo test -p octo-tui widget`
- [ ] 3. Select with the mouse (after: 2)
  - edit: `crates/octo-tui/src/app.rs` | read: `crates/octo-tui/src/app.rs:1291-1323`, `crates/octo-tui/src/app.rs:1480-1500`, `crates/octo-tui/src/app.rs:3340-3360`
  - contract: `Action::Copy(String)`; a left press on `Target::Term` in Normal/Scroll starts a selection, after the passthrough check; a press on another tile still focuses it
  - contract: `origin` = event position minus `Target::Term { col, row }`, so `Target` doesn't change
  - contract: drag, wheel and release go to the selection before anything else; release returns `Copy` and flashes
  - tests: drag copies, plain click doesn't, drag over the sidebar stays in the pane, mouse-mode pane gets the drag in Normal and selects in Scroll
  - done: `cargo test -p octo-tui mouse`
- [ ] 4. Cancel and auto-scroll (after: 3)
  - edit: `crates/octo-tui/src/app.rs` | read: `crates/octo-tui/src/app.rs:473-510`, `crates/octo-tui/src/app.rs:556-595`, `crates/octo-tui/src/app.rs:1105-1125`
  - contract: `tick` calls `autoscroll`; a key, paste, focus change, removal or resize of the pane clears `selection`
  - contract: Esc while selecting is swallowed; other keys cancel and are then handled as usual
  - done: `cargo test -p octo-tui selection`

--- session cut: app -> terminal ---

- [ ] 5. Deliver to the clipboard (after: 3)
  - edit: `crates/octo-tui/src/clipboard.rs` (new), `crates/octo-tui/src/lib.rs`, `crates/octo-tui/Cargo.toml` | read: `crates/octo-tui/src/lib.rs:180-210`
  - also: `crossterm = { version = "0.29", features = ["osc52"] }` in the root `Cargo.toml`, used as `crossterm.workspace = true`
  - contract: `tool(macos: bool, env: impl Fn(&str) -> bool, exists: impl Fn(&str) -> bool) -> Option<&'static [&'static str]>` — pure, unit tested
  - contract: `copy(text: String) -> io::Result<()>` — OSC 52, then the tool in a tokio task: stdin piped, output discarded, errors ignored
  - done: `cargo test -p octo-tui clipboard`
- [ ] 6. Try it in a real terminal (after: 4, 5)
  - run: `cargo run -p octo -- --session copytest`, then `cargo run -p octo -- --session copytest kill-server --forget`
  - check: two splits, a busy pane, scrollback, `vim` with `:set mouse=a`, wide chars; compare with `wl-paste`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`

## Fresh session
- [ ] 7. Write `docs/decisions/0022-copy-selection.md` from `git diff` + `PLAN.md`; update `docs/agents.md`, `docs/architecture.md:148-150` and the Shift+drag note in ADR 0014
  - done: records shipped behavior and deviations from `PLAN.md`
