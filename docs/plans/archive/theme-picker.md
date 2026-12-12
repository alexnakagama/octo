Status: done 2026-12-11

# Live theme picker
**Goal:** Prefix `t` lists the themes and previews the selected one on the whole UI. Enter applies it and saves it to `config.toml`; Esc goes back.   **ADR:** to write (0020); builds on `docs/decisions/0019-themes.md` and `0009-config-file.md`
## Decisions
- The preview is derived, never stored: `App::theme()` returns the selected preset while the picker is open, otherwise `saved_theme`. Any path that leaves the mode undoes the preview, including server messages that change `mode` (`open_new_workspace`).
- Renaming the field `theme` to `saved_theme` makes the compiler find every reader.
- `octo-tui` never touches files (ADR 0009). It calls a `save_theme` callback in `TuiOptions`; the `octo` binary supplies it.
- Save with `toml_edit` 0.23 so comments and formatting survive. It shares `toml_parser` with the `toml` 0.9 already in use. Rejected: editing the line by hand, which breaks on multi-line strings and tables.
- A failed save keeps the theme for this session and shows the error in the status line.
- The box sits at the bottom right, above the status line, so the sidebar and pane headers stay visible during the preview.
- Each row shows swatches in that preset's own colors.
- Mouse works as in the overview: the wheel moves, a click applies, a click outside cancels.
## Assumptions
- Only this client changes. Other attached clients get the new theme at their next attach.
- Agent output stays unthemed (ADR 0019), so the preview changes only octo's own UI.
- Saving writes `theme = "default"` explicitly rather than removing the key.
- No protocol change; `PROTOCOL_VERSION` stays.
## Touches
- `crates/octo-tui/src/{theme,app,view,lib}.rs` (modify)
- `crates/octo/src/{config,main}.rs`, `crates/octo/Cargo.toml`, `Cargo.toml`, `Cargo.lock` (modify)
- `docs/agents.md`, `docs/architecture.md`, `docs/decisions/0020-theme-picker.md` (new)
## Risks
- ⚠ Assigning `doc["theme"] = value(..)` drops the comment after the old value. Copy the old value's decor to the new one.
- ⚠ Renaming a temp file over a symlinked config (common with dotfiles) replaces the link. Canonicalize the path first, and keep the file's permissions.
- The file may have been edited or broken since attach. Re-read it on every save, and never write a result that `config::parse` rejects.
