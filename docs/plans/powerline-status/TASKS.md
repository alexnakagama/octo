# Tasks: powerline status line
Status: not started

- [ ] 1. Add the `nerd_font` config key
  - edit: `crates/octo/src/config.rs` | read: `crates/octo/src/config.rs:15-60`, `:220-230` (how `mouse` is done), tests at `:249-280`
  - contract: `Config.nerd_font: bool`; `RawConfig.nerd_font: Option<bool>` → `unwrap_or(false)`; `Default` is false
  - done: `cargo test -p octo config`

- [ ] 2. Plumb it to `App` (after: 1)
  - edit: `crates/octo/src/main.rs:438`, `crates/octo-tui/src/lib.rs:55-71,135-137`, `crates/octo-tui/src/app.rs:656-662`
  - contract: `TuiOptions.nerd_font: bool`; `App.nerd_font: bool` (false in `App::new`), set as `app.nerd_font = opts.nerd_font` next to `saved_theme`
  - done: `cargo build`

--- session cut: config -> status line ---

- [ ] 3. Write the segment helper in `status.rs`
  - edit: `crates/octo-tui/src/status.rs` | read: `crates/octo-tui/src/view.rs:383-392` (`width`)
  - contract: `const RIGHT: &str = "\u{e0b0}"; LEFT = "\u{e0b2}"; THIN_RIGHT = "\u{e0b1}"; THIN_LEFT = "\u{e0b3}"`; `fn segments(run: Vec<(Vec<Span<'static>>, Color)>, side: Side, outer: Color, theme: &Theme) -> Vec<Span<'static>>` with `enum Side { Left, Right }`. Each segment gets its bg and a space of padding each side; `Left` ends with `RIGHT` (fg last bg, bg `outer`); `Right` starts with `LEFT` (fg first bg, bg `outer`); between segments an arrow fg=prev bg, bg=next bg, or the thin one in `muted` when equal. Empty run → empty vec.
  - done: `cargo test -p octo-tui status::tests::segments` (cases: one, two, equal bgs, empty, glyph width is 1)

- [ ] 4. Use it on the left side
  - edit: `crates/octo-tui/src/status.rs:210-310` | read: `:19-110` (`mode_badge`, `context`)
  - contract: when `app.nerd_font`: badge segment (bg from `mode_badge`'s style), plus in `Normal` with no flash a `context` segment on `theme.surface`; then `rest`/flash as today. The `room` passed to `context` subtracts the caps. Flag off → identical output (existing tests unchanged).
  - done: `cargo test -p octo-tui status::` (new: `powerline_badge_ends_in_an_arrow`, `powerline_context_is_a_segment`, `powerline_flash_stays_plain`)

- [ ] 5. Use it on the right side
  - edit: `crates/octo-tui/src/status.rs:143-208`
  - contract: when `app.nerd_font`, each form of the ladder is `[menu hint plain] + segments([counts on surface, waiting on theme.waiting], Right, status_bg)`; the waiting count keeps `on_accent` bold; forms without a segment drop the caps. Same order, same `find(width <= room)`.
  - done: `cargo test -p octo-tui status::` (new: `powerline_counts_are_segments`, `powerline_right_side_shrinks_and_never_overlaps` at widths 30–120, as at `:575`)

## Fresh session
- [ ] 6. Document the key
  - edit: `README.md:230-240` (one line `nerd_font = false  # powerline status line; needs a Nerd Font`), `docs/agents.md:414-420`
  - done: `rg -n nerd_font README.md docs/agents.md` shows both
- [ ] 7. Write `docs/decisions/0041-powerline-status-line.md` from `git diff` + `PLAN.md`
  - done: records shipped behavior and deviations from `PLAN.md`; then run Verify from `CLAUDE.md`
