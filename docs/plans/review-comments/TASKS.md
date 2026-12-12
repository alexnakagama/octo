# Tasks: review comments
Status: not started

- [ ] 1. Show untracked files' contents in the diff
  - edit: `crates/octo-core/src/worktree.rs`, `crates/octo-core/Cargo.toml` | read: `crates/octo-core/src/worktree.rs:213-250`, `:394-418`, `:554-601`
  - contract: `diff(wt, max) -> Result<(String, bool), WorktreeError>` unchanged; no more `untracked: ` lines unless the temp index fails (then fall back to them)
  - contract: temp index = copy of `git rev-parse --git-path index` in a `TempDir`; `git ls-files -z --others --exclude-standard` piped to `git --literal-pathspecs add -N --pathspec-from-file=- --pathspec-file-nul`; skip if none
  - contract: diff args gain `-c core.quotePath=false -c core.bigFileThreshold=4m`, `--src-prefix=a/ --dst-prefix=b/`
  - contract: tests cover a name with a space and non-ASCII, `diff.noprefix=true`, and `git status --short` being the same before and after
  - done: `cargo test -p octo-core worktree`

--- session cut: octo-core -> octo-tui ---

- [ ] 2. Parse diff text into rows
  - edit: `crates/octo-tui/src/review.rs` (new), `crates/octo-tui/src/lib.rs` | read: `crates/octo-tui/src/lib.rs:4-14`
  - contract: `pub enum RowKind { Meta, Hunk, Context, Added, Removed }`
  - contract: `pub struct Row { pub file: Option<usize>, pub old: Option<u32>, pub new: Option<u32>, pub kind: RowKind }`
  - contract: `pub struct Parsed { pub files: Vec<DiffFile>, pub rows: Vec<Row> }`, `pub struct DiffFile { pub path: String, pub first_row: usize }`; `pub fn parse(lines: &[String]) -> Parsed`, `rows.len() == lines.len()`, never panics on cut or odd input
  - contract: count hunk lines from `@@ -a,b +c,d @@`, so a removed `-- x` (shown as `--- x`) isn't a header; strip the trailing tab git adds to names with spaces; deleted files use the `---` path; binary files and pure renames use the `diff --git` line
  - done: `cargo test -p octo-tui review`
- [ ] 3. Comments: create, re-anchor, format
  - edit: `crates/octo-tui/src/review.rs`
  - contract: `pub struct Comment { pub path: String, pub lines: Option<LineRef>, pub quote: Vec<String>, pub text: String, pub rows: (usize, usize), pub outdated: bool }`
  - contract: `pub enum LineRef { New(u32, u32), Old(u32, u32) }` — `Old` only if every line was removed
  - contract: `pub fn comment(parsed: &Parsed, lines: &[String], rows: (usize, usize), text: String) -> Option<Comment>` — `None` without a file; header rows give `lines: None`
  - contract: `pub fn reanchor(comments: &mut [Comment], parsed: &Parsed, lines: &[String])` — nearest match to the old line wins; updates `lines` and `rows`; a match clears `outdated`
  - contract: `pub fn format_prompt(comments: &[Comment]) -> String` — diff order; `path:12-15`, "(removed lines)" or "(outdated)", quote capped at 20 lines, then text; strips control chars except `\n` and `\t`
  - done: `cargo test -p octo-tui review`
- [ ] 4. Line cursor, file jumps and ranges in `App`
  - edit: `crates/octo-tui/src/app.rs` | read: `:225-234`, `:784-818`, `:1565-1585`, `:1695-1720`, `:3640-3737`
  - contract: `DiffView` gains `pub parsed: Parsed, pub cursor: usize, pub anchor: Option<usize>`; `fn selected_rows(&self) -> (usize, usize)`; a range is clamped to the hunk it started in
  - contract: `offset` moves only as needed to keep `cursor` visible; the wheel moves `offset` and clamps `cursor` into view; update the two scroll tests that assert `offset`
  - done: `cargo test -p octo-tui diff`
- [ ] 5. Comment prompt and drafts
  - edit: `crates/octo-tui/src/app.rs` | read: `:196-204`, `:655-668`, `:806-818`, `:844-870`, `:1142-1160`, `:1269-1312`
  - contract: `pub drafts: HashMap<PaneId, Vec<Comment>>`, entry removed in `remove`; `PromptFor::Comment` (stays `Copy`)
  - contract: Enter and Esc return to `Mode::Diff` with cursor kept; empty text saves nothing; `reviewed_pane` also answers for `PromptFor::Comment`
  - contract: `on_paste` in any `Mode::Prompt` appends to `input`, newlines become spaces, control chars dropped, sends nothing
  - contract: `c` edits the non-outdated comment ending on the cursor row if no range is active, else adds; `x` deletes the last comment there, outdated or not; flash if the row has no file
  - done: `cargo test -p octo-tui comment`
- [ ] 6. Refresh and re-anchor
  - edit: `crates/octo-tui/src/app.rs` | read: `:717-721`, `:784-796`
  - contract: `R` sends `ClientMsg::Diff`; `open_diff` also accepts `Mode::Diff` when `diff.pane == pane`, keeping cursor and offset (clamped) and dropping the range; a reply during a prompt is ignored
  - contract: every accepted diff calls `reanchor` on that pane's drafts
  - done: `cargo test -p octo-tui diff`
- [ ] 7. Send the review
  - edit: `crates/octo-tui/src/app.rs` | read: `:534-580`, `:619-621`, `:1142-1160`; `crates/octo/src/main.rs:686-700`
  - contract: `s` returns one bracketed-paste `Input`, clears that pane's drafts, leaves the review; each refusal (no comments, exited, permission prompt, no bracketed paste) flashes and keeps drafts and view
  - contract: `pending_enter: Option<(PaneId, Instant)>`; `tick` pushes `Input { data: b"\r" }` to `queued` once 100 ms have passed, unless the pane is gone, exited or at a permission prompt (flash instead)
  - contract: shell commands (basename of `info.command[0]`) get no Enter; flash "review pasted, press Enter to send"
  - done: `cargo test -p octo-tui send_review`

--- session cut: app -> view ---

- [ ] 8. Draw cursor, range, gutter and status
  - edit: `crates/octo-tui/src/view.rs` | read: `:905-967`, `:1164-1216`, `:1818-1860`, `:2174-2187`
  - contract: `draw_diff(f, diff: &DiffView, drafts: &[Comment], theme, area)`; one-column gutter with `●` in `theme.accent` (`theme.warn` if outdated); cursor and range rows use `theme.selection` as background; `Row.kind` picks the color, so `+++`/`---` headers are no longer green or red
  - contract: badge shows the number of comments; hints add `c`, `s`, `R`; a comment under the cursor replaces the hints
  - contract: the prompt shows the end of `input` when it's wider than the status line
  - done: `cargo test -p octo-tui draws`
- [ ] 9. Warn about unsent comments before merge and discard
  - edit: `crates/octo-tui/src/view.rs` | read: `:978-1072`
  - contract: the confirm dialog adds `N unsent comments will be lost` if the pane has drafts, and its box fits the extra line
  - done: `cargo test -p octo-tui confirm`

## Fresh session
- [ ] 10. Try it in a real session, then run Verify from `CLAUDE.md`
  - contract: `octo --session review-test`, a Claude agent with a worktree: new file, range comment, refresh after an edit, send; then `octo --session review-test kill-server --forget`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
- [ ] 11. Write `docs/decisions/0024-review-comments.md` from `git diff` + `PLAN.md`; add a "Reviewing changes" section to `docs/agents.md`; update `docs/architecture.md:3-21`, `:119-122`, `:159`; note the amendment in ADR 0006
  - done: records shipped behavior and deviations from `PLAN.md`; plan moved to `docs/plans/archive/review-comments.md`
