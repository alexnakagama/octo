Status: done 2026-12-24
# Custom themes
**Goal:** Define themes in `config.toml` that start from a preset and change some colors, and pick them with prefix `t`.   **ADR:** new 0099 (task 6); amends [0019](../../decisions/0019-themes.md), which rejected custom palettes, and [0020](../../decisions/0020-theme-picker.md).
## Decisions
- Format: `[themes.mine]` with `extends = "nord"` (default: `default`), color keys, and an optional `[themes.mine.syntax]`. Not `[[theme]]`: the `theme` key is already a string.
- UI keys are the 18 `Color` field names of `Theme`; syntax keys are `keyword`, `string`, `comment`, `number`, `type`, `function`. From now on these names are config format: renaming one breaks files.
- Colors are `#rrggbb`, through the existing `parse_color`.
- `extends` accepts presets only, so there are no chains or cycles.
- On a preset without syntax colors (`default`), setting one syntax color turns highlighting on; the unset ones use `text`.
- Errors name the theme and the key: unknown key or `extends`, bad color, empty name, or a preset's name.
- `RawTheme` collects colors in a flattened map instead of 18 `Option`s; `Theme::set` rejects unknown keys, since serde can't combine `flatten` with `deny_unknown_fields`.
- Themes are identified by name, not by equal colors: a custom theme may equal its preset.
- Opening the picker reloads the custom themes through a callback, so `octo-tui` still touches no files. If the theme in use changed, it is recolored too. On error the old list stays and a toast says why.
- Picker: `✓` on the saved theme; custom themes in name order under a `custom` heading after the presets. The heading can't be selected or clicked.
## Assumptions
- ⚠ Low-contrast custom colors are accepted without a warning.
- ⚠ A broken custom theme stops `octo` at startup, like any other config error, even if it isn't in use.
- A theme removed from the file while in use stays until detach; the next attach then fails with "unknown theme".
- Reload covers `[themes]` only, not a hand-edited `theme` key. No protocol change.
## Touches
- `crates/octo-tui/src/{theme,app,lib,view}.rs`, `crates/octo/src/{config,main}.rs`
- `README.md`, `docs/agents.md`, `docs/decisions/0099-custom-themes.md` (new)
## Risks
- The heading makes screen rows differ from theme indexes: drawing, scrolling and hit-testing must share one mapping.
- The reload error's toast may be hidden by the picker, which is also at the bottom right: check by hand.
