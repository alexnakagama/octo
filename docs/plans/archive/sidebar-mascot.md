Status: done 2026-12-20

# Sidebar mascot
**Goal:** a small octopus at the bottom of the wide sidebar, one arm per agent, each arm posed and colored by its agent's state.   **ADR:** none yet (0084 at the end); extends [0035](../../decisions/0035-status-line-and-logo.md), [0082](../../decisions/0082-welcome-launchpad.md)

## Decisions
- Wide sidebar only: the rail (5 cols) has no room — slim mode hides it.
- Lowest priority for rows: entries, then sub-agent trees (`with_trees`), then the mascot, only if its whole height fits in the free rows left (+1 blank row above). Never shrinks entries.
- Arm i = the i-th agent in `app.sidebar_order()`, so arms match the list order. Max 8 arms; with more agents, `+N` follows the arms.
- Arm state follows `sidebar_glyph`'s rule: `needs_attention()` counts as waiting, so PR trouble raises an arm too.
- Poses: idle/starting curled, working sways (2 poses on `app.frame`), waiting raised and waving, exited limp (`ok` or `error` color). Colors come from existing theme roles; no new roles.
- Head reuses the logo's gradient (`theme.logo_color`) and blink timing; arms use state colors.
- `animations = false` freezes the arms in their state pose (no sway or wave, no blink); colors still show. No new config key.
- No reactions to events, no protocol, daemon or config changes.
- New pure module `octo-tui/src/mascot.rs`, like `logo.rs`, so it's testable without a terminal.

## Assumptions
- ⚠ `app.sidebar_order()` lists the agents the sidebar shows (current workspace); check when wiring task 3.
- About 5 rows × ≤20 cols fits the 29-col inner sidebar; exact art is decided in task 1.
- With no agents the sidebar shows no mascot (the welcome screen has the big logo).

## Touches
- `crates/octo-tui/src/mascot.rs` (new), `crates/octo-tui/src/lib.rs` (mod line), `crates/octo-tui/src/view.rs` (modify), `README.md`, `docs/architecture.md` if it lists TUI modules, `docs/decisions/0084-sidebar-mascot.md` (new)

## Risks
- A busy sidebar rarely has 6 free rows, so the mascot shows mostly with few agents. That's acceptable: it's decoration.
- Box/arc glyphs may be missing in some fonts; prefer plain ASCII like the logo.
- Colorblind users: pose, not only color, must tell the states apart (tested in task 1).
