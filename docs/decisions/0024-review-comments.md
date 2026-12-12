# ADR 0024: Review comments in the diff view

Status: Accepted
Date: 2026-12-12
Amends: [ADR 0006](0006-review-and-merge.md)

## Context

[ADR 0006](0006-review-and-merge.md) lets you read an agent's diff, then merge or
discard it. Asking for changes meant leaving the diff and retyping which file and
lines you meant. New files showed only their names, so they could not be reviewed.

## Options considered

For where comments live:

- In the daemon, with new protocol messages: they would survive detaching, at the
  cost of new state and an incompatible protocol change. Rejected.
- In the client, sent as ordinary `Input` (chosen).

For showing new files:

- `git diff --no-index` per file: one process per file. Rejected.
- `git add -N` on a temporary copy of the index (chosen). The real index and the
  object store stay untouched.

## Decision

**Diff.** The daemon copies the worktree's index to a temporary directory, keeping
its modification time (git's racy-file check depends on it), marks the untracked
files there as intended to be added, and diffs with `GIT_INDEX_FILE` pointing at the
copy. If that fails, the untracked names are listed as before. The diff forces `a/`
and `b/` prefixes and `core.quotePath=false`, so user config can't break parsing,
sets `core.bigFileThreshold=4m`, and is no longer trimmed. `octo diff` changes the
same way. `tempfile` is now a normal dependency of `octo-core`.

**Keys.** A line cursor replaces plain scrolling. `j`/`k`, arrows, paging and `g`/`G`
move it, `]`/`[` jump between files, `Space` starts or drops a range, `c` comments or
edits the comment ending on that line, `x` deletes it, `s` sends and `R` refreshes.
Esc drops a range first, then closes. A range can't leave its hunk. A comment made
on a file or hunk header is about the whole file.

**Drafts** are kept per pane in the client until sent, the pane closes or you detach.
Every new diff re-anchors them by path and quoted lines, taking the match nearest the
old line number. If the code is gone, the comment moves to the file's first row,
is marked outdated, and is still sent with a note saying so.

**Sending** builds one message with each comment's `path:lines`, up to 20 quoted
lines and the text, with control characters stripped so code in a diff can't end the
paste early. It goes as a bracketed paste, followed at least 100 ms later by Enter as
a second `Input`. Then the diff closes and the drafts are dropped.

- Refused if the program has no bracketed paste, since each newline would submit part
  of the review.
- Refused while the pane is exited or shows a permission prompt, since Enter could
  approve it. Checked again before the delayed Enter.
- Allowed while the agent is working.
- If the pane's command is a shell (`sh`, `bash`, `zsh`, `fish`, `dash`), no Enter is
  sent, so quoted code can't run by itself.

**Merge and discard** say how many unsent comments will be lost.

No protocol change.

## Consequences

- Gains: changes can be asked for, line by line, without leaving octo.
- Agents without hooks (Codex) never report a permission prompt, so the guard can't
  protect them.
- Text already typed in the agent's input box is sent along with the review.
- Detaching within about 200 ms of sending loses the Enter, leaving the review typed
  but not submitted.
- Closing a pane or workspace, or quitting, drops drafts without mentioning them.
- `diff` now also copies the index and runs `git add -N`, adding to the stall ADR 0006
  mentions on large repositories.
- A tracked file over 4 MiB now shows as binary.
- The sidebar's `+I −D` still leaves out the lines of untracked files.
- Not included: mouse selection in the diff, a side-by-side view, saving drafts
  across detach, commenting from the CLI.
