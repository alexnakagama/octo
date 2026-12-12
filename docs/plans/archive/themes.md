Status: done 2026-12-11
# Themes and sidebar polish
**Goal:** Draw all UI chrome from one palette, pick it with `theme = "<name>"` in the config, and make the sidebar and menus easier to scan.   **ADR:** to write (0019); config rules come from `docs/decisions/0009-config-file.md`
## Decisions
- `Theme` is a `Copy` struct of color roles in `octo-tui`, with no trait and no new dependency — the config crate only calls `Theme::parse`, like `Prefix::parse`.
- Refactor first (tasks 1–3) with identical output, then presets, then layout — each diff stays reviewable.
- The default preset keeps today's exact colors — nobody's UI changes color on upgrade.
- Presets: `default`, `catppuccin-mocha`, `catppuccin-latte`, `tokyo-night`, `gruvbox-dark`. An unknown name is a config error that lists the valid ones (ADR 0009).
- Every chrome area sets both fg and bg from the theme, so a light preset works on a dark terminal and vice versa. `default` uses `Color::Reset` for `text` and `base`.
- Agent output (`widget.rs`) is never themed.
- Sidebar words only for `waiting` and `exited`; other states show just the glyph. The pane header keeps the word for every state.
- Sidebar entries get a blank row between them only when all entries fit, so long lists lose no space.
- Menus get rounded borders but no extra padding: items already start with a space, and `hit` depends on the inner area.
## Assumptions
- ⚠ Presets use RGB. Terminals without truecolor will approximate or garble them; `default` stays on ANSI/indexed colors.
- Read once at attach. No live theme picker, custom palettes, or light/dark detection.
- The new empty screen (logo, keys, profiles) is a separate feature.
## Touches
- `crates/octo-tui/src/theme.rs` (new), `crates/octo-tui/src/{view,app,lib}.rs` (modify)
- `crates/octo/src/{config,main}.rs` (modify)
- `docs/agents.md`, `docs/decisions/0019-themes.md` (new)
## Risks
- `sidebar_rows` drives both drawing and mouse hits. Gap rows must belong to no entry, and the scroll logic must stay gap-free.
- Existing view tests check text, not colors, so task 1 adds style assertions before the refactor.
