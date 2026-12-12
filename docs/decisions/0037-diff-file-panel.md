# ADR 0037: File panel and viewed marks in the diff

Status: Accepted
Date: 2026-12-12

Extends [ADR 0024](0024-review-comments.md) (review comments).
Amended by: [ADR 0040](0040-diff-design.md) (header rows are hidden and file headers are drawn as bars).

## Context

The diff view was one long patch. `]`/`[` jumped between files, but nothing listed
them or recorded which ones had been read, so reviewing a large change meant keeping
track by hand, and again after every refresh.

## Decision

The diff lists the changed files beside the patch, and `v` marks a file as viewed,
which folds it to one row.

**Client only.** Everything comes from the patch the client already has. No protocol,
daemon, config, theme or dependency change.

**Viewed and folded are one state.** A folded file keeps only its `diff --git` row,
drawn as `▸ ✓ path  +I −D`. Marking moves to the next unviewed file below, without
wrapping; unmarking stays on the file.

**Rows stay absolute.** The cursor, the range and `Comment.rows` still index the
patch, so comments, ranges and re-anchoring are unchanged. Only the scroll offset
indexes the rows on show (`DiffView.visible`).

**A mark lasts as long as the changes do.** Marks are kept per pane and path with a
fingerprint of the file's patch, and dropped on a refresh that finds it different or
gone. The fingerprint skips `@@` rows, and the `index` row of a file with hunks, so
an update from the base that only shifts lines keeps the mark. A binary file has no
hunks, so its `index` row counts. Like draft comments, marks survive closing the
diff, not detaching.

**The panel has no keyboard focus.** It highlights the cursor's file; `]`/`[` and
clicks select. Its scroll follows from the cursor's file, so drawing and hit-testing
share one helper. Rejected: `Tab` into the panel, which adds a second cursor and
mode.

**Layout.** Files are grouped under their directory, in patch order. The panel shows
with two or more files in a tile at least 90 columns wide, and `f` hides or shows it
until the client detaches.

## Consequences

- A file can't be folded without marking it, or peeked into without unmarking it.
- Viewed marks don't gate merging, pull requests or sending. Comments in folded files
  are still sent.
- `untracked:` rows belong to no file: they are never folded or listed in the panel.
- Context lines are part of the fingerprint, so a change from the base right next to
  a hunk clears the mark. A renamed file loses it too.
- In a truncated diff the last file is cut, so its mark covers only the part shown,
  and may clear when an earlier file changes size. Files cut off entirely lose theirs.
- A file at the repository root listed after a directory's files has no heading of
  its own; only its smaller indent sets it apart.
- The longer key hints push the agent counts off narrow status lines
  ([ADR 0035](0035-status-line-and-logo.md)). The hints don't mention `f`.
