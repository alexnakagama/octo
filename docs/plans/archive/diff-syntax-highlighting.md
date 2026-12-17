Status: done 2026-12-17
# Syntax highlighting in the diff view
**Goal:** color code tokens in diff rows, keeping the add/remove row and word tints as backgrounds. Client only; no protocol change.   **ADR:** amends `docs/decisions/0040-diff-design.md` (which lists "no syntax highlighting" and "no new dependency"); new ADR 0071.

## Decisions
- syntect, `default-features = false`, features `parsing`, `default-syntaxes`, `regex-fancy`: pure Rust, ~40 grammars. Rejected: tree-sitter (C build, one crate per language); a hand-rolled lexer (too rough).
- Grammar scopes map to 6 kinds, `Token::{Keyword, String, Comment, Number, Type, Function}`, and colors come from a per-preset `SyntaxColors`, so the diff matches the UI. No syntect themes.
- `default` theme: `Theme::syntax` returns `None`, so it looks exactly as it does today (it has no tints either).
- Two parse streams per hunk: old = context + removed, new = context + added. Parser state resets at every hunk header and every file.
- Highlight once, when the diff opens or refreshes (`app.rs:1398`, the only `DiffView::new` call outside tests), and store the result in `DiffView.tokens`. Never per frame.
- Layering: the row tint and word tint stay as backgrounds and words stay bold; the token color is the foreground; untokenized code keeps today's style.
- Config `diff_highlight` (default `true`), wired like `nerd_font`.

## Assumptions
- Ranges are byte ranges into the code after the one-byte sign, the same convention as `Parsed.words` (diff.rs:174-178) minus 1.
- ⚠ Files over 5,000 patch rows are left unhighlighted; the limit is a guess and hasn't been measured.
- ⚠ The release binary grows by about 2–3 MB from the bundled syntax dump.

## Touches
- `Cargo.toml`, `crates/octo-tui/Cargo.toml` (modify)
- `crates/octo-tui/src/highlight.rs` (new), `crates/octo-tui/src/lib.rs` (mod)
- `crates/octo-tui/src/theme.rs`, `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/diff.rs`
- `crates/octo/src/config.rs`, `crates/octo/src/main.rs`

## Risks
- A hunk that starts mid-file can be misread inside an unclosed comment or string; the reset limits the damage to that hunk.
- The token colors must pass ≥4.5 contrast on `base`, the ok/error row tints and the word tints in 5 presets, which may take a few rounds of tuning.
- Loading syntect's `SyntaxSet` is slow (tens of ms), so load it once in a `std::sync::LazyLock`.
