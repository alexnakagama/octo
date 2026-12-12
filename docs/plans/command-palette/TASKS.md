# Tasks: command palette
Status: not started

Line numbers are from before task 1; `app.rs` and `view.rs` shift as you edit, so find symbols by name. Paths are in `crates/octo-tui/src/`.

- [ ] 1. Add the command table
  - edit: `commands.rs` (new), `lib.rs` (`mod commands;`) | read: `view.rs:1695-1760`, `app.rs:2550-2700`
  - contract: `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Command` — one variant per prefix command, without arrows and digits
  - contract: `pub enum Entry { One(Command), Keys { keys: &'static str, label: &'static str, commands: &'static [Command] } }` — `Keys` covers `n/p`, `(/)`, arrows, `1-9`
  - contract: `pub struct Group { pub title: &'static str, pub review: bool, pub entries: &'static [Entry] }`, `pub const GROUPS: &[Group]` — same order and labels as `key_groups`
  - contract: `Command::key(self) -> char`, `label(self) -> &'static str` (menu: "new"), `title(self) -> &'static str` (palette: "New agent"), `from_key(char) -> Option<Command>` (includes `j`/`k`), `all(review: bool) -> impl Iterator<Item = Command>`
  - done: `cargo test -p octo-tui commands::` (every command's key maps back to it; keys are unique)
- [ ] 2. Run prefix keys through `Command`
  - edit: `app.rs` | read: `app.rs:2550-2700`
  - contract: `fn run_command(&mut self, command: Command) -> Vec<Action>`; `on_key_prefix` keeps the double prefix, arrows and digits, then calls `from_key`
  - done: `cargo test -p octo-tui prefix` (no existing test edited)
- [ ] 3. Build the prefix menu from `GROUPS` (after: 1)
  - edit: `view.rs` | read: `view.rs:1695-1830`
  - contract: delete `key_groups` and its `KeyGroup` type; `key_column(group: &Group, theme: &Theme) -> (Vec<Line<'static>>, u16)`; output unchanged
  - done: `cargo test -p octo-tui prefix_`
- [ ] 4. Add the matcher
  - edit: `palette.rs` (new), `lib.rs` (`mod palette;`)
  - contract: `pub fn score(query: &str, fields: &[&str]) -> Option<u32>` — empty query is `Some(0)`; word starts and consecutive letters score higher; must not panic on non-ASCII
  - done: `cargo test -p octo-tui palette::` (`rev` ranks "Review diff" over "fix-reverse"; `api back` matches name plus workspace)

--- session cut: commands and matcher -> palette state and UI ---

- [ ] 5. Add the palette mode: rows, keys, paste (after: 2, 4)
  - edit: `app.rs`, `palette.rs`, `view.rs` (only the `draw_status` arm, to compile) | read: `app.rs:1345-1356`, `app.rs:1610-1656`, `app.rs:1748-1802`, `app.rs:1890-1938`, `view.rs:1441-1490`
  - contract: `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum PaletteRow { Pane(PaneId), Workspace(WorkspaceId), Command(Command) }`; `Mode::Palette { selected: Option<PaletteRow> }` — `None` when nothing matches
  - contract: `pub enum PaletteLine { Heading(&'static str), Row(PaletteRow) }`; `App::palette_lines(&self) -> Vec<PaletteLine>` — order as in PLAN.md
  - contract: `fn palette_pick(&mut self, row: PaletteRow) -> Vec<Action>` — sets `Normal`, clears `input`, then `show`, `switch_workspace` or `run_command`
  - contract: `:` in `on_key_prefix` opens it; `on_paste` accepts it like `Mode::Prompt`, then selects the first row; status line shows ↑/↓ select, enter run, esc close
  - done: `cargo test -p octo-tui palette` (urgent agent first; pane in another workspace; close asks; discard asks; Enter on a removed pane runs nothing; paste filters)
- [ ] 6. Draw the palette and handle the mouse (after: 5)
  - edit: `view.rs`, `app.rs` | read: `view.rs:142-212`, `view.rs:430-482`, `view.rs:508-570`, `view.rs:2205-2280`, `app.rs:2078-2130`, `app.rs:2255-2275`
  - contract: `fn palette_area(screen: Rect) -> Rect` — at most 64×20, centered, above the status line, usable on tiny screens
  - contract: `fn palette_scroll(lines: &[PaletteLine], selected: Option<PaletteRow>, height: u16) -> (Option<usize>, usize)` — used by `draw_palette` and `hit`; the first row keeps its heading visible
  - contract: `Target::PaletteRow(PaletteRow)`, `Target::PaletteOutside`; a click picks, outside closes, a heading does nothing, the wheel moves; add to `fades_background`
  - contract: input line with `truncate_start` and `▏`, then rows: agents show glyph, name, state and workspace; commands show the title and, right-aligned, the key; "no matches" when empty
  - done: `cargo test -p octo-tui palette` (grouped drawing, hit after scrolling, 20×6 screen doesn't panic)

## Fresh session
- [ ] 7. Document it and verify everything
  - edit: `docs/decisions/0031-command-palette.md` (new), `docs/agents.md` (next to the prefix `g` bullet, line 375), `docs/architecture.md` (ADR list; prefix `g` mention, line 113) | read: `docs/decisions/0030-inline-inputs.md`, `git diff`, `PLAN.md`
  - contract: the ADR records shipped behavior and deviations from `PLAN.md`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
