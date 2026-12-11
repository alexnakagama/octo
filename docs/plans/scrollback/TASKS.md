# Tasks: scrollback and scroll mode
Status: not started

- [ ] 1. Keep server scrollback and replay it in snapshots
  - edit: `crates/octo-core/src/term.rs` | read: `crates/octo-core/src/term.rs:10-12,88-125,158-165`, vt100 `screen.rs:156-200,401-420`
  - contract: `SERVER_SCROLLBACK = 2000` (update doc comment); new `fn history_formatted(screen: &vt100::Screen) -> Vec<u8>` (encoding in PLAN.md); `Emulator::snapshot(&self) -> Vec<u8>` = history ++ `state_formatted()`. Empty history adds nothing.
  - tests: print 50 numbered lines into a 4×10 emulator, replay the snapshot into `Parser::new(4,10,2000)`: `scrollback_len` is equal, every history row matches, the visible screen matches. Also cover 2 lines (N < rows) and 0 lines.
  - done: `cargo test -p octo-core term`

- [ ] 2. Prove history reaches a late-attaching client
  - edit: `crates/octo-server/tests/attach.rs` | read: `crates/octo-server/tests/attach.rs:88-108`
  - contract: test `late_attach_gets_scrollback`: the pane runs `seq 1 100` in a small size; the late client feeds `Snapshot.data` into a vt100 parser with scrollback and finds `1` in its history (add `vt100` dev-dep if missing)
  - done: `cargo test -p octo-server --test attach late_attach_gets_scrollback`

--- session cut: core/server -> tui ---

- [ ] 3. Scroll API on the mirror
  - edit: `crates/octo-tui/src/mirror.rs` | read: `crates/octo-tui/src/mirror.rs:9-60`
  - contract: `scroll_by(&mut self, delta: isize)` (+ = older, clamped to `0..=scrollback_len`), `scroll_to(&mut self, offset: usize)`, `scroll_offset(&self) -> usize`, `scrollback_len(&self) -> usize`; `reset` keeps the previous offset (clamped) after rebuilding
  - done: `cargo test -p octo-tui mirror`

- [ ] 4. Scroll mode in `App`
  - edit: `crates/octo-tui/src/app.rs` | read: `crates/octo-tui/src/app.rs:23-37,262-336,399-451`
  - contract: `Mode::Scroll`; prefix `[` enters it and returns `Action::SetMouseCapture(true)`; keys as listed in PLAN.md; leaving calls `scroll_to(0)` and returns `SetMouseCapture(false)`; `pub fn on_scroll(&mut self, lines: isize) -> Vec<Action>` (no-op outside Scroll); leave Scroll if the focused pane is removed. No `Input` is sent while in Scroll.
  - done: `cargo test -p octo-tui app`

- [ ] 5. Wire mouse capture and wheel events
  - edit: `crates/octo-tui/src/lib.rs` | read: `crates/octo-tui/src/lib.rs:14-17,48-66,100-135`
  - contract: `SetMouseCapture(b)` runs `EnableMouseCapture`/`DisableMouseCapture`; `Event::Mouse` ScrollUp/ScrollDown → `app.on_scroll(+3/-3)`; the restore guard (line ~53) always disables mouse capture
  - done: `cargo clippy -p octo-tui --all-targets -- -D warnings`

- [ ] 6. Scroll indicator and prefix hint
  - edit: `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/view.rs:127-230`
  - contract: status line in Scroll: `SCROLL +offset/len  ↑↓ PgUp/PgDn g/G  q exit`; Prefix hint gains `[ scroll`; cursor already hidden outside Normal (line 167). Add a `widget.rs` test that `TermView` shows scrollback rows when the offset is > 0.
  - done: `cargo test -p octo-tui`

- [ ] 7. Manual check
  - run: `cargo run -p octo -- --session sb`, spawn a shell, `seq 1 5000`, scroll with Ctrl-Space `[` and the wheel, resize the window, detach and re-attach (history still there), then `octo --session sb kill-server`
  - done: full Verify from CLAUDE.md passes

## Fresh session
- [ ] 8. Docs: add a "Scrollback" section to ADR 0002 (server history, encoding, no version bump) and update "Known limits" in `docs/architecture.md`, working from `git diff` + `PLAN.md`
  - done: records shipped behavior and deviations from `PLAN.md`
