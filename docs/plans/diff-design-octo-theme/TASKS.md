# Tasks: designed diff view and `octo` theme
Status: not started

All paths are under `crates/octo-tui/src/` unless they start with `docs/` or `README.md`.

- [ ] 1. Add the `octo` preset
  - edit: `theme.rs`, `app.rs` (tests) | read: `theme.rs:64-80,172-217`, `app.rs:6770-6800`
  - contract: `fn octo() -> Theme`, second in `PRESETS` (`[Preset; 6]`); `ThemeRow(3)` in the `app.rs` test now names another preset
  - colors: base 0d1428, text d6def5, muted 7682a8, tab a3aed0, border 2a3660, accent b79cff, on_accent 080d1c, status_bg 080d1c, surface 111a33, selection 22305a, surface_focused 2c3b6b, starting 6cb6ff, working 5fd4c4, waiting ff8f70, idle 5f6b91, ok 7fd99a, error f2557a, warn ffc857
  - done: `cargo test -p octo-tui theme`
- [ ] 2. Add computed tints
  - edit: `theme.rs` | read: `theme.rs:77-111,219-297`
  - contract: `pub fn tint(&self, color: Color, amount: f32) -> Option<Color>` — `base` blended toward `color`; `None` unless both are RGB
  - contract: `pub const ROW_TINT: f32 = 0.12; pub const WORD_TINT: f32 = 0.25;`
  - test: `text` on both tints of `ok` and `error` has contrast ≥ 4.5 in every non-default preset; `default` gives `None`
  - done: `cargo test -p octo-tui theme::`

--- session cut: theme -> parsing ---

- [ ] 3. Parse what the new view needs
  - edit: `review.rs` | read: `review.rs:10-57,89-127,177-255,549-686`
  - contract: `pub enum FileChange { Modified, Added, Deleted, Renamed { from: String } }`, as `DiffFile.change`
  - contract: `Parsed.hidden: Vec<bool>`, one per row — true only for the noise rows listed in PLAN.md, never `first_row`
  - contract: `Parsed.number_width: usize` — digits of the largest line number, at least 3
  - contract: `Parsed.words: HashMap<usize, Range<usize>>` — row to changed byte range of its raw line, sign excluded; empty ranges left out
  - contract: `fn changed_words(old: &str, new: &str) -> Option<(Range<usize>, Range<usize>)>` — on char boundaries; `None` if under a third of the longer line is common
  - note: a `\ No newline` row doesn't end a removed/added run; fingerprints must not change
  - done: `cargo test -p octo-tui review::`
- [ ] 4. Leave hidden rows out of the view (after: 3)
  - edit: `app.rs`, `view.rs` (tests) | read: `app.rs:335-393,1280-1311`, `view.rs:3786-3826`
  - contract: `DiffView::new` and `set_viewed` build `visible` with one shared helper that skips `parsed.hidden`
  - test: `j`/`k`, `G`, the wheel and a range started on the file bar never put the cursor on a hidden row; `R` keeps the cursor valid
  - done: `cargo test -p octo-tui -- diff draws_`

--- session cut: state -> drawing ---

- [ ] 5. Move drawing to `diff.rs`, with bars, numbers and hunk rows (after: 4)
  - edit: `diff.rs` (new), `view.rs`, `lib.rs` | read: `view.rs:1457-1472,1642-1721,3771-3926,4055-4071`
  - contract: `pub fn draw(f: &mut Frame, diff: &DiffView, drafts: &[Comment], theme: &Theme, area: Rect)` replaces `draw_diff`
  - contract: column 0 is the comment dot, then the number right-aligned in `number_width`, a space, then sign and code; rows without a number leave it blank
  - contract: in the bar the counts win over a long path (`truncate_start`); all file text goes through `printable`
  - done: `cargo test -p octo-tui -- diff draws_`
- [ ] 6. Tint changed rows and words (after: 2, 5)
  - edit: `diff.rs` | read: `theme.rs:77-125`
  - contract: the row tint reaches the right edge; code is `text`, sign and number `ok`/`error`; words use `WORD_TINT` and bold
  - contract: without tints, code keeps `ok`/`error` text; `selection` still paints over everything
  - test: one RGB preset and `default`; tabs and wide characters before a changed word
  - done: `cargo test -p octo-tui diff::`

## Fresh session
- [ ] 7. Update docs and write `docs/decisions/0040-diff-design.md` from `git diff` + `PLAN.md`
  - edit: ADR 0040 (new), `README.md:230-234`, `docs/agents.md:460-463`, `docs/architecture.md:34,72,209-212`; "Amended by" lines in ADRs 0019 and 0037
  - done: `grep -n '"octo"\|`octo`' README.md docs/agents.md` shows the theme; ADR records deviations from `PLAN.md`
- [ ] 8. Check by hand and run Verify
  - check: `cargo run -p octo -- --session diffdesign` in a scratch repo with a modified, new, deleted, renamed and binary file; try `octo`, `default` and `catppuccin-latte`, then `kill-server`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
