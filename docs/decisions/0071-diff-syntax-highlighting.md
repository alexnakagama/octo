# ADR 0071: Syntax highlighting in the diff view

Status: Accepted
Date: 2026-12-17

Amends [ADR 0040](0040-diff-design.md) (no syntax highlighting, no new dependency).

## Context

ADR 0040 gave diff rows line numbers, row tints and changed-word tints, but the code
itself is one color per row, which makes it harder to read than in an editor.

## Options considered

- tree-sitter. Needs a C build and one crate per language. Rejected.
- A hand-rolled lexer. Too rough across languages. Rejected.
- syntect with its own themes. The diff wouldn't match the rest of the UI. Rejected.
- syntect for parsing only, with colors from octo's presets (chosen).

## Decision

**Client only.** No protocol or daemon change. `octo-tui` adds `syntect` without default
features (`parsing`, `default-syntaxes`, `regex-fancy`), so it stays pure Rust. The
grammars are loaded once, on first use.

**Six kinds.** Grammar scopes map to keyword, string, comment, number, type and
function. Everything inside a comment or a string takes its color; operators and
scopes outside the six keep the row's usual style. The grammar is picked by file
extension, then by file name; unknown files are not highlighted.

**Two streams per hunk.** The old side is parsed from context and removed rows, the new
side from context and added rows, so a removed `/*` doesn't comment out added code.
Context rows show the new side's tokens. Both streams start over at each hunk header.

**Once per diff.** Tokens are computed when the diff opens or refreshes and kept in
`DiffView.tokens`, aligned with the patch lines; drawing only reads them. A file with
more than 5,000 patch rows is skipped. If a grammar fails on a line, the rest of that
side of the hunk is left plain.

**Token color in front, tints behind.** The token sets the foreground; the row tint and
the changed-word tint stay as backgrounds, and changed words stay bold.

**Colors belong to the theme.** Each RGB preset has a `SyntaxColors`. A test checks that
every token color has a contrast of at least 4.5 on `base` and on the row and word
tints of `ok` and `error`. `default` has none and draws diffs as before.

**Key.** `diff_highlight` in `config.toml`, on by default. When off, nothing is parsed.

## Deviations from the plan

None.

## Consequences

- A hunk that starts inside a comment or a string is misread, at most until the next
  hunk header.
- Parsing runs on the UI thread when a diff opens or refreshes, and the first one also
  loads the grammars. The 5,000-row limit is a guess and hasn't been measured.
- Parsing also runs under the `default` theme, which draws none of it.
- The binary bundles syntect's default grammars (estimated at 2–3 MB, not measured).
- Only syntect's default grammars are recognized.
- To pass the contrast test, token colors can differ from a preset's upstream palette.
