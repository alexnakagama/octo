# Tasks: toast notifications
Status: not started

- [ ] 1. Add the toast model
  - edit: `crates/octo-tui/src/toast.rs` (new), `crates/octo-tui/src/lib.rs:4-30` (add `mod toast;`)
  - read: `crates/octo-tui/src/app.rs:600-670` (Pulse/PulseKind pattern)
  - contract: `pub enum ToastKind { Info, Waiting, Done, Failed, Warn }`; `pub struct Toast { pub text: String, pub kind: ToastKind, pub pane: Option<PaneId>, pub born: Instant }`; `pub struct Toasts` with `push(&mut self, t: Toast)` (replaces a toast for the same `pane`, keeps the newest 3), `expire(&mut self, now: Instant, ttl: Duration)`, `remove(&mut self, i: usize) -> Option<Toast>`, `iter()` newest first, `fade(&self, i, now, ttl) -> f32` (1.0 → 0.0 over the last 500ms)
  - done: `cargo test -p octo-tui toast::`

- [ ] 2. Route flash and agent events into toasts
  - edit: `crates/octo-tui/src/app.rs`
  - read: `app.rs:36` (FLASH_FOR), `:769` (flash field), `:1044-1046` (`flash()`), `:1088-1090` (`set_flash`), `:1097-1112` (`tick`), `:1234-1276` (`update`)
  - contract: replace the `flash` field with `pub toasts: Toasts`. `set_flash(msg)` pushes an `Info` toast. `flash() -> Option<&str>` returns the newest Info text. `tick()` calls `toasts.expire(Instant::now(), FLASH_FOR)`. In `update()`: started waiting → `Waiting` toast with `pane: Some(id)`; `Exited{Some(0)|None}` → `Done` "{name} finished"; other exits → `Failed` "{name} failed (exit {code})"; PR trouble → `Warn` with the pane. Skip the focused pane, as today. The waiting cooldown still applies.
  - done: `cargo test -p octo-tui app::` (existing `a.flash()` asserts pass; add `exit_of_unfocused_pane_toasts`, `waiting_toast_names_the_pane`)

- [ ] 3. Drop the flash from the status line
  - edit: `crates/octo-tui/src/status.rs`
  - read: `status.rs:460-540`, tests `:762` and `:908`
  - contract: remove the uses of `app.flash()` at `:467`, `:486`, `:493-495`, `:536`. The context segment always shows. Rewrite the two flash tests to assert that the status line ignores toasts.
  - done: `cargo test -p octo-tui status::`

--- session cut: model -> drawing ---

- [ ] 4. Draw toasts
  - edit: `crates/octo-tui/src/view.rs`
  - read: `view.rs:57-104` (Areas/layout), `:337-346` (`state_glyph`), `:500-595` (`draw`), `:724-729` (`overlay_block`), `:427-470` (`width`/`truncate`), `:361-374` (tint fallback pattern)
  - contract: `pub fn toast_areas(app: &App, main: Rect) -> Vec<(usize, Rect)>`: top-right of `main`, 3 rows each, width `min(width(text)+4, main.width/2)`, dropped when out of rows. `fn draw_toasts(f, app, main)` is called last in `draw`: `Clear`, a rounded block with bg `base`, the border colored by kind and faded with `theme.tint(color, fade)` when `app.animations`, a glyph (`state_glyph` for agent kinds, `›` for Info, `!` for Warn), and truncated text.
  - done: `cargo test -p octo-tui view::tests::toast` (add `toast_draws_top_right`, `toasts_stack_newest_first`, `long_toast_is_truncated`, `toast_sits_below_the_bar`)

- [ ] 5. Click a toast to jump
  - edit: `crates/octo-tui/src/view.rs` (`Target` `:157`, `hit` `:202`), `crates/octo-tui/src/app.rs` (`on_mouse` `:2788`, left press near `:2919-2932`)
  - contract: `Target::Toast(usize)`. `hit` checks `toast_areas` first, in `Mode::Normal` only. A left press on `Toast(i)` runs `toasts.remove(i)`, then `self.show(pane)` if it has one. The click never reaches `Target::Term`.
  - done: `cargo test -p octo-tui toast` (add `click_on_toast_focuses_its_pane`, `click_on_info_toast_dismisses_it`)

## Fresh session
- [ ] 6. Write `docs/decisions/0073-toasts.md` from `git diff` + `PLAN.md`. Update `docs/agents.md`/help text if they mention the flash.
  - done: records the shipped behavior and any departures from `PLAN.md`. `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` passes.
