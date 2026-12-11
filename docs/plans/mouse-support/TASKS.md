# Tasks: mouse support
Status: not started

- [ ] 1. Add `mouse` to the config file and `TuiOptions`
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `crates/octo-tui/src/lib.rs` | read: `crates/octo/src/config.rs:14-35`, `crates/octo/src/main.rs:391-396`, `crates/octo-tui/src/lib.rs:40-47`
  - contract: `Config.mouse: bool` (default true); `RawConfig.mouse: Option<bool>`; `TuiOptions.mouse: bool`, passed to `App::new` as a new last arg; stored as `App.mouse: bool`
  - done: `cargo test -p octo config`

- [ ] 2. Extract the shared layout helpers in view.rs
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:120-188` (sidebar), `view.rs:467-485` (overview area)
  - contract: `fn sidebar_rows(app: &App, inner: Rect) -> Vec<(PaneId, Rect)>` (one rect per entry, 1–2 rows tall); `fn overview_area(screen: Rect, n: usize) -> Rect`; `draw_sidebar`/`draw_overview` use them; output doesn't change
  - done: `cargo test -p octo-tui view`

- [ ] 3. Add hit-testing
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:20-60` (Areas, layout, tile_areas), `view.rs:189-225` (draw_pane/diff placement)
  - contract: `pub enum Target { Sidebar(PaneId), Header(PaneId), Term { pane: PaneId, col: u16, row: u16 }, Diff, OverviewRow(usize), OverviewOutside }`; `pub fn hit(app: &App, screen: Rect, col: u16, row: u16) -> Option<Target>` — in Overview mode, test only the overlay; `Term` coordinates are relative to the term rect; diff is drawn inside the focused term area (view.rs:221)
  - done: `cargo test -p octo-tui hit_`

- [ ] 4. Encode mouse events for passthrough
  - edit: `crates/octo-tui/src/keys.rs` | read: `keys.rs:53-60`
  - contract: `pub fn encode_mouse(ev: &MouseEvent, col: u16, row: u16, mode: vt100::MouseProtocolMode, enc: vt100::MouseProtocolEncoding) -> Option<Vec<u8>>` — respects the mode (Press: press only; PressRelease: +release; ButtonMotion/AnyMotion: +drag/move); SGR `ESC[<b;x;yM/m`; default `ESC[M` + bytes, None if x/y > 223; modifier bits shift=4, alt=8, ctrl=16; wheel = 64/65
  - done: `cargo test -p octo-tui encode_mouse`

--- session cut: view/keys -> app ---

- [ ] 5. Add `App::on_mouse` for focus, zoom, sidebar and overview
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:174-190` (App), `app.rs:511-548` (overview), `app.rs:550-580` (focus), `app.rs:877-896` (test helpers)
  - contract: `pub fn on_mouse(&mut self, ev: MouseEvent, target: Option<Target>) -> Vec<Action>`; left-press only: Sidebar/Header/Term on another pane → focus it (leave scroll if needed); Header on focused → toggle `zoomed`; OverviewRow(i) → focus `overview_order()[i]`, Mode::Normal; OverviewOutside → Mode::Normal; Prefix/Spawn/Confirm → ignored
  - done: `cargo test -p octo-tui mouse_`

- [ ] 6. Handle the wheel and pass events through to panes (after: 4, 5)
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:618-642` (on_scroll, leave_scroll), `app.rs:669-690` (diff keys), `app.rs:783-787` (`[`)
  - contract: Term on focused pane with `mouse_protocol_mode() != None` and not Scroll → `Action::Send(ClientMsg::Input{..encode_mouse..})`; otherwise wheel up → focus + Mode::Scroll + scroll_by; wheel down in Scroll reaching offset 0 → leave_scroll; Diff → move `DiffView.offset` within bounds; Overview → move selection. When `self.mouse`, `[` and `leave_scroll` emit no `SetMouseCapture`
  - done: `cargo test -p octo-tui mouse_ && cargo test -p octo-tui scroll`

- [ ] 7. Wire it into the event loop
  - edit: `crates/octo-tui/src/lib.rs` | read: `lib.rs:80-90`, `lib.rs:135-139`, `lib.rs:164-165`
  - contract: enable capture at startup when `opts.mouse` (the guard at lib.rs:69 already disables it); `Event::Mouse(m)` → `app.on_mouse(m, view::hit(&app, size, m.column, m.row))`; drop the inline wheel handling and `WHEEL_LINES` if unused (move it to app.rs)
  - done: `cargo clippy -p octo-tui --all-targets -- -D warnings`; manual: `cargo run -p octo -- --session mouse`, click tiles/sidebar, wheel, `o`+click, `vim` with `:set mouse=a`; then `octo --session mouse kill-server`

## Fresh session
- [ ] 8. Write `docs/decisions/0014-mouse-support.md` from `git diff` + `PLAN.md`; add `mouse` to `docs/decisions/0009-config-file.md:38`; update `docs/architecture.md` (Known limits: "no mouse focus") and the key docs
  - done: records shipped behavior and deviations from `PLAN.md`; full Verify passes
