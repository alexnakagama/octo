Status: done 2026-12-12
# Search in scrollback
**Goal:** In scroll mode, `/` searches the focused pane's history as you type. `n`/`N` move between matches, and every visible match is highlighted.   **ADR:** to be written as `docs/decisions/0036-scrollback-search.md`; extends [0002](../../decisions/0002-screen-sync.md)
## Decisions
- Client only: the text comes from `PaneMirror`. No protocol or config change, no new dependency.
- Searching is a sub-state of scroll mode (`App.search: Option<Search>`), not a `Mode::Prompt`. Focus, workspace and pane-removal code checks `Mode::Scroll` to release the mouse; another mode would slip past it. `leave_scroll` is the one place that clears it.
- `Search` owns its text instead of sharing `App.input`, because `n`/`N` need it after typing ends.
- Highlights are computed from the visible rows at draw time, so they stay right while output arrives. The whole history is scanned only when the query changes or on `n`/`N`.
- The current match is kept as (row, column) in the view, not as a history line: at the 2000-row cap, old lines drop off and line numbers shift. Scrolling by hand or a new snapshot clears it, and `n` then continues from the view.
- The search goes backwards: `/` finds the nearest match at or above the bottom of the view, `n` goes to older ones, `N` to newer. Both wrap around.
- Plain text with smart case: case matters only if the query has an uppercase letter. No regex.
- Jumping leaves the view alone if the match is visible, else centers it.
- While typing: Enter keeps the search, Esc drops it and restores the scroll position. Afterwards Esc drops the search first and a second Esc leaves scroll mode; `q` always leaves.
## Assumptions
- ⚠ `n` means older (as in tmux after a backward search), not "down" as after `/` in vim.
- ⚠ A match split across a wrapped row isn't found. Replayed history has lost its wrap marks anyway (ADR 0002).
- Out of scope: regex, searching several panes, searching the diff view, a `/` shortcut from normal mode, search history.
## Touches
- `crates/octo-tui/src/search.rs` (new)
- `crates/octo-tui/src/{mirror,widget,app,status,view,lib}.rs` (modify)
- `docs/agents.md`, `docs/architecture.md`, `docs/decisions/0036-scrollback-search.md` (new)
## Risks
- Programs on the alternate screen have no history, so only their visible screen is searched. Check by hand with Claude Code and Codex before calling this done.
- Each keystroke scans up to 2000 rows. If that lags on wide panes, scan on Enter only.
- The `3/17` count is taken at the last jump, so it can lag behind new output.
