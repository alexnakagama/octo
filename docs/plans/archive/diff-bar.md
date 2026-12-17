Status: done 2026-12-17
# Diff bar in tile headers
**Goal:** Each tile header shows how much its agent has changed, `+12 −3 ▰▰▰▰▰`, so you see the size and kind of change without opening the sidebar or diff.
**ADR:** amends [0021](../../decisions/0021-ui-polish.md) (header layout)
## Decisions
- TUI only. `PaneInfo.changes: Option<DiffStat>` (`octo-protocol/src/messages.rs:111-118`, `:384`) is already refreshed every 2s by the daemon, so there is no protocol change or `PROTOCOL_VERSION` bump.
- The bar is a GitHub-style ratio: 5 `▰` blocks, `ok` for the share of added lines and `error` for removed. When both counts are non-zero each side gets at least 1 block, so the green share is clamped to 1..=4.
- Placement: right after the state label (and exit code), before the todo, subagent and queue badges and the activity: `name · working · +12 −3 ▰▰▰▰▰ · 3/5 · …`.
- Narrow headers: the place is pinned first, as today. Then the changes take room before the other badges. If the full form doesn't fit, the bar is dropped and the counts stay; if the counts don't fit either, the changes are dropped. The activity still shrinks first.
- Hidden when `changes` is `None` or both counts are 0, as in the sidebar and cards.
- The format matches the cards (`view.rs:3050-3052`): ` +N` in `ok`, ` −M` in `error`.
- The sidebar and overview cards are not changed.
## Assumptions
- The bar is always 5 blocks wide, whatever the size of the change; the counts carry the size.
- ⚠ A header with changes leaves less room for the activity text. This is accepted because activity is what shrinks.
## Touches
- `crates/octo-tui/src/view.rs` (modify: a helper, `draw_pane`, and tests)
- `docs/agents.md` (header description), `docs/decisions/0074-diff-bar.md` (new)
## Risks
- The existing header tests (`view.rs:4545-4710`) use the `worktree_app` helper (`:3640`), which sets `changes`. Their expected rows may now include the changes and need updating on purpose.
