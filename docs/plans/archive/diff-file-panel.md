Status: done 2026-12-12
# Diff file panel and viewed marks
**Goal:** List the changed files beside the diff and jump between them; mark a file as viewed to fold it, until its changes differ.   **ADR:** builds on [0024](../../decisions/0024-review-comments.md); new 0037 in the last task

## Decisions
- Client only (`octo-tui`): no protocol, config, theme or dependency change.
- `cursor`, `anchor` and `Comment.rows` stay absolute rows of the patch; only `offset` becomes an index into a new `visible` list — comments, ranges and `reanchor` need no change.
- Viewed and folded are one state. A folded file keeps only its `diff --git` row, drawn as `▸ ✓ path  +I −D`.
- `v` toggles the mark on the cursor's file. Marking moves to the next unviewed file below (no wrap); unmarking stays on the file.
- Marks live in `App.viewed`, per pane and path, with a fingerprint of the file's patch. Like drafts, they survive closing the diff, not detaching.
- The fingerprint skips `@@` rows, and the `index` row of files that have hunks, so an update from base that only shifts lines keeps the mark. Binary files have no hunks, so their `index` row counts.
- The panel has no keyboard focus: it highlights the cursor's file. `]`/`[` and clicks select. Rejected: `Tab` into the panel, which adds a second cursor and mode.
- Files are grouped under their directory, in patch order. The scroll is computed from the cursor's file, so drawing and hit-testing share one helper.
- The panel shows with 2+ files when the tile is at least 90 columns wide; `f` hides or shows it for the session.

## Assumptions
- ⚠ No way to fold without marking, or to peek into a viewed file without unmarking it.
- Viewed files don't gate merge, PR or send; comments in folded files are still sent.
- `untracked:` rows belong to no file: never folded, not in the panel.

## Touches
- `crates/octo-tui/src/{review,app,view,status}.rs` (modify)
- `docs/agents.md`, `docs/architecture.md` (modify), `docs/decisions/0037-diff-file-panel.md` (new)

## Risks
- A missed use of `offset` as an absolute row scrolls wrongly only once something is folded; task 2's tests must fold a file above the cursor.
- In a truncated diff the last file is cut, so its mark covers only the part shown, and may clear when an earlier file changes size.
- The longer key hints push the agent counts off narrow status lines (the left side always wins, ADR 0035).
