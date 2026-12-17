# Tasks: syntax highlighting in the diff view
Status: not started

- [ ] 1. Add syntect and the highlighter module
  - edit: `Cargo.toml` (workspace dep), `crates/octo-tui/Cargo.toml`, `crates/octo-tui/src/highlight.rs` (new) + `mod highlight;` in `crates/octo-tui/src/lib.rs:4-29` | read: `crates/octo-tui/src/review.rs:12-75`
  - contract: `pub enum Token { Keyword, String, Comment, Number, Type, Function }`; `pub type Tokens = Vec<Vec<(Range<usize>, Token)>>` (one entry per patch line, empty for meta/hunk/unknown); `pub fn highlight(parsed: &Parsed, lines: &[String]) -> Tokens`. Syntax is picked by extension, then by file name; `SyntaxSet` lives in a `LazyLock`; files over `MAX_ROWS = 5000` are skipped. No unwrap/expect.
  - tests: a Rust keyword, string and comment; a removed `/*` doesn't affect the added side; the state resets at `@@`; an unknown extension gives empty vectors; `tokens.len() == lines.len()`
  - done: `cargo test -p octo-tui highlight`
- [ ] 2. Give themes syntax colors
  - edit: `crates/octo-tui/src/theme.rs` | read: `theme.rs:10-38`, `153-266`, `350-362`
  - contract: `pub struct SyntaxColors { keyword, string, comment, number, kind, function: Color }`; a `syntax: Option<SyntaxColors>` field on `Theme` (`None` in `default`); `pub fn syntax(&self, t: Token) -> Option<Color>`. Add the new field to `colors()` in the tests only if that test still makes sense.
  - tests: extend `text_is_readable_on_tints` so each token color is ≥4.5 on `base` and on both tints of `ok`/`error`; `default_theme_has_no_tints` also asserts that `syntax` is `None`
  - done: `cargo test -p octo-tui theme`

--- session cut: highlighter -> diff view ---

- [ ] 3. Store tokens on the diff view (after: 1)
  - edit: `crates/octo-tui/src/app.rs` (`DiffView` at 330-350, the open path at 1398, `App` fields at 731/801), `crates/octo-tui/src/diff.rs:202-216` (test `view()` helper)
  - contract: `pub tokens: Tokens` on `DiffView`, empty from `new`; at app.rs:1398, `if self.diff_highlight { diff.tokens = highlight::highlight(&diff.parsed, &diff.lines) }`; new `pub diff_highlight: bool` on `App`, default `true`
  - tests: open a `.rs` patch through the app path and check `tokens` isn't empty; with the flag off, it is empty
  - done: `cargo test -p octo-tui diff_`
- [ ] 4. Paint tokens in `diff::row` (after: 2, 3)
  - edit: `crates/octo-tui/src/diff.rs:142-191`
  - contract: split `rest` at token edges and at the word range; fg = `theme.syntax(token)`, else the current `code` style; the word part keeps `bg(word_bg)` + BOLD. Context rows are tokenized too (they return early at 157-159 today). Ranges that aren't on a char boundary are ignored, never sliced.
  - tests: next to `tints_changed_rows_and_words` (diff.rs:274), a keyword cell has the syntax fg and the row-tint bg; a word cell has the syntax fg, the word bg and bold; under `Theme::default()` the cells are unchanged
  - done: `cargo test -p octo-tui diff::tests`
- [ ] 5. Add the `diff_highlight` config key
  - edit: `crates/octo/src/config.rs` (25, 97, 124, 338, tests near 462/565), `crates/octo-tui/src/lib.rs` (74, 153), `crates/octo/src/main.rs:462`
  - contract: `diff_highlight = false` in `config.toml` turns it off; default `true`
  - done: `cargo test -p octo config`

## Fresh session
- [ ] 6. Write `docs/decisions/0071-diff-syntax-highlighting.md` from `git diff` + `PLAN.md`; mark 0040 as amended by 0071
  - done: records the shipped behavior and any deviations from `PLAN.md`; the full Verify from CLAUDE.md passes
