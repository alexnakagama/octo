Status: done 2026-12-13
# Profile icons
**Goal:** show a coloured Unicode icon for each agent's profile (orange `✻` for Claude) next to its name in the sidebar, overview and pane header. No images.   **ADR:** to write: `docs/decisions/0043-profile-icons.md`

## Decisions
- `PaneInfo` gains `profile: String`; bump `PROTOCOL_VERSION` 16 → 17. The TUI can't get the profile another way: `name` can be renamed, `command` can be overridden.
- Icons are client-only. Defaults live in a new `octo-tui/src/icons.rs`; `octo-core` and the protocol carry only the profile name.
- Defaults: `claude` → `✻` `#D97757` · `codex` → `❂` in theme text colour · `shell` → `$` in theme muted · any other profile → `›` muted. `color: None` means "use the theme", so light themes still work.
- Config: a top-level `icons = "unicode" | "off"` (default `unicode`; parse rejects others with a message, so `"image"` can be added later). Overrides go in `[[icon]]` tables (`profile`, `glyph`, optional `color = "#rrggbb"`), following the `[[profile]]` array style. They are not fields on `[[profile]]`, because that would require a `command` just to restyle a built-in.
- Flow: like `nerd_font`: `Config` → `TuiOptions.icons: IconSet` → `App.icons`.
- Draw the icon after the state glyph and before the name, in `sidebar_entry`, `grouped_entry`, `draw_card`, `draw_overview_list` and `draw_pane`. The status line doesn't show the agent's name today, so it's left out.

## Assumptions
- The manifest already stores `SavedPane.profile`, so restored panes get it without a manifest change.
- ⚠ `✻` (U+273B) and `❂` (U+2742) are East-Asian-Width neutral, so they take 1 column. A terminal that treats ambiguous characters as wide would misalign them; the user can override them with `[[icon]]`.
- ⚠ The slim sidebar (ADR 0033) loses 2 columns of name to `icon + space`. That's accepted; names already truncate.

## Touches
- `crates/octo-protocol/src/{lib.rs,messages.rs}` (modify)
- `crates/octo-core/src/engine.rs` (modify)
- `crates/octo-tui/src/{icons.rs (new),lib.rs,app.rs,view.rs}` (modify)
- `crates/octo/src/{config.rs,main.rs}` (modify)
- Test literals of `PaneInfo` in `octo-server/src/notify.rs`, `octo-tui/src/{status,view,app}.rs`, `octo/src/main.rs`

## Risks
- There are 14 `PaneInfo {` literals (mostly tests) that must gain the field. If many tests need it, a test helper could replace them.
