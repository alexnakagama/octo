Status: done 2026-12-12

# Review comments in the diff view
**Goal:** Comment on lines of an agent's diff (prefix `v`) and send every comment to that agent as one prompt, without leaving octo.
**ADR:** `docs/decisions/0024-review-comments.md`; amends [ADR 0006](../../decisions/0006-review-and-merge.md)
## Decisions
- Comments live in the client; the review goes out as ordinary `Input`. No protocol change, no `PROTOCOL_VERSION` bump.
- New files show their contents: the daemon copies the worktree's index to a temp dir, runs `git add -N` on the untracked files there (`GIT_INDEX_FILE`), and diffs with it. The real index and object store stay untouched (checked with git 2.56). Rejected: `git diff --no-index`, one process per file.
- The diff forces `a/` `b/` prefixes and `core.quotePath=false`, because user config (`diff.noprefix`, `diff.mnemonicPrefix`) would break parsing. `core.bigFileThreshold=4m` keeps a huge file from being read in.
- Keys in the diff view: `j`/`k`/arrows/paging/`g`/`G` move a line cursor (the view follows), `]`/`[` next/previous file, `Space` starts or drops a range, `c` comments (or edits the comment ending on that line), `x` deletes it, `s` sends, `R` refreshes. `m` is unchanged. Esc drops a range first, then closes; `q` closes.
- Comment box: single line in the status bar, like rename. Paste works there, with newlines turned into spaces.
- Drafts are kept per pane in `App` until sent, the pane closes or you detach. Closing the diff keeps them.
- Every new diff re-anchors the drafts by path and quoted lines. If the code is gone, the comment moves to the file's first row (or row 0), is marked outdated, and is still sent with a note saying so.
- Sending needs bracketed paste; without it each newline would submit a partial prompt, so octo refuses with a flash. Control characters are stripped from the message, so code in a diff can't end the paste early.
- Enter follows as a second `Input` at least 100 ms later (as `octo send` does), driven by `App::tick`.
- Refused while the pane is exited or shows a permission prompt, since Enter could approve it. Checked again just before the delayed Enter. Sending while the agent is working is allowed.
- If the pane's command is a plain shell (`sh`, `bash`, `zsh`, `fish`, `dash`), the review is pasted without Enter, so quoted code can't run by itself.
## Assumptions
- ⚠ After sending, the diff closes and the drafts are cleared, showing the agent's pane.
- ⚠ Comments on a file header or hunk header apply to the whole file. A range can't cross a hunk.
- A commented line gets a `●` in a one-column gutter; the comment under the cursor is shown in the status bar.
- Out of scope: mouse selection in the diff, side-by-side view, saving drafts across detach, `octo review` on the CLI.
- The sidebar's `+I −D` still leaves out lines of untracked files.
## Touches
- `crates/octo-core/src/worktree.rs`, `crates/octo-core/Cargo.toml` (`tempfile` moves from dev to normal dependency)
- `crates/octo-tui/src/review.rs` (new), `crates/octo-tui/src/{app,view,lib}.rs`
- `docs/agents.md`, `docs/architecture.md`, `docs/decisions/`
## Risks
- Agents without hooks (Codex) never report a permission prompt, so the guard can't protect them.
- Text already typed in the agent's input box is sent along with the review.
- `diff` now also copies the index and runs `git add -N`, adding to the stall ADR 0006 mentions on large repositories.
- A tracked file over 4 MiB now shows as binary.
- Detaching within ~200 ms of sending loses the Enter, leaving the review typed but not submitted.
