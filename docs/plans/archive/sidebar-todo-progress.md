Status: done 2026-12-14
# Todo progress in the sidebar
**Goal:** Show an unfinished todo list's progress (`▰▰▱ 2/5`) on each agent's second line in the wide sidebar, so you can compare progress without opening the overview.   **ADR:** amends `docs/decisions/0042-todo-progress.md` ("Not in the sidebar")

## Decisions
- Client-only: `PaneInfo.todos` already carries `TodoProgress { done, total, current }`, so there is no protocol change and no `PROTOCOL_VERSION` bump.
- New pure helper `todo::compact` (a 3-cell bar and the count, with no current item). The current item would repeat the activity text that already fills line 2.
- Progress goes before the status text on line 2. It is drawn only if it fits whole; the status text is cut first (same rule as the tile header deviation in ADR 0042). When space is short, the bar is dropped before the count.
- Shown only while `done < total`. A finished `✓ 5/5` would sit in the sidebar of every idle agent; cards and the status line still show it.
- One shared builder for line 2, used by both the flat entry (`sidebar_detail`) and the grouped entry's inline line 2, so the two can't drift apart.
- The slim rail (ADR 0033), tree rows and one-line entries (`height == 1`) are unchanged.

## Assumptions
- Line 2 exists only when `height > 1` (`sidebar_density`). Dense lists that drop to one line simply lose the progress.
- ⚠ Narrow wide-sidebar widths (about 20–24 columns) leave little room for the status text once `▰▰▱ 2/5 ` (8 cols) is added. That's accepted, since the count is the more useful of the two.

## Touches
- `crates/octo-tui/src/todo.rs` (modify), `crates/octo-tui/src/view.rs` (modify), `docs/decisions/0042-todo-progress.md` (amend), `README.md` (one line)

## Risks
- `sidebar_entry` builds line 2 in two places (flat `sidebar_detail` at `view.rs:1403-1410`, grouped inline at `view.rs:1376-1384`). If only one is changed, the two orders will look different.
