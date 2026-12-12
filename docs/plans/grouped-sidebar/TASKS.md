# Tasks: sidebar grouped by state
Status: not started

- [ ] 1. Store each pane's sidebar group and order by it
  - edit: `crates/octo-tui/src/app.rs` | read: `crates/octo-tui/src/app.rs:405-418`, `:498-540`, `:591-617`, `:756-769`, `:889-899`, `:1240-1254`, `:1852-1877`, `:3605-3660`, `:4590-4602`
  - contract: `pub enum SidebarGroup { NeedsYou, Working, Quiet }` (derive `Ord`) with `fn of(&PaneInfo) -> Self`
  - contract: `PaneEntry.group: SidebarGroup`, set from `of` when created; `fn settle(&mut self, now_ms: u64)` on `PaneEntry` moves it at once to `NeedsYou`, otherwise only if `now_ms - state_since >= GROUP_HOLD_MS` (3000, saturating). Call it in `update`, in `upsert` for a known pane, and for every pane in `tick`
  - contract: `App::sidebar_order()` in `Attention` sorts by `(group, position in waiting_by_age, id)`; a pane held in `NeedsYou` goes after the waiting ones
  - contract: `pub fn sidebar_groups(&self) -> Vec<(SidebarGroup, Vec<PaneId>)>` — splits `sidebar_order()`; no empty groups
  - test: short working burst doesn't move a row; a 3 s one does after `tick`; waiting moves at once; PR trouble on an idle pane is `NeedsYou`
  - done: `cargo test -p octo-tui app::tests`

- [ ] 2. Lay out headings and per-group heights (after: 1)
  - edit: `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/view.rs:260-272`, `:517-530`, `:738-819`, `:3779-3843`
  - contract: `enum SidebarRow { Heading(SidebarGroup, usize), Pane(PaneId) }`; `fn sidebar_rows(app: &App, inner: Rect) -> Vec<(SidebarRow, Rect)>`; `Created` gives the same rects as today
  - contract: grouped layouts, first that fits: (a) group heights, blank row between groups; (b) same, no blanks; (c) headings, one line each; (d) one line each, no headings, scrolled to the focused pane
  - contract: `hit` and `renames_in_place` match only `SidebarRow::Pane`; clicking a heading does nothing
  - test: rows for (a)–(d), a click on a heading, the focused pane visible in (d); update `hit_sidebar_rows_follow_attention_order` (add `tick`, new rows)
  - done: `cargo test -p octo-tui sidebar`

- [ ] 3. Draw headings and grouped entries (after: 2)
  - edit: `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/view.rs:299-343`, `:742-781`, `:821-942`, `:3560-3569`
  - contract: heading = ` NEEDS YOU` / ` WORKING` / ` QUIET`, bold, count right-aligned; colors `waiting` / `working` / `muted`
  - contract: `fn grouped_entry(app: &App, p: &PaneEntry, total: usize, height: u16) -> Vec<Line<'static>>`. Line 1: mark, glyph, name, age at the right. Line 2: as `sidebar_detail`, without the age. Line 3: base, PR, `+I −D`
  - contract: without a line 3, those badges go on line 1 before the age if they fit, dropped in today's order (PR, base, then stats)
  - contract: `Quiet` names are `muted` unless focused; the focus bar covers every line; `▎` and renaming in place still work
  - contract: the grouped title is ` octo ` with no count; `Created` keeps the count
  - test: permission text on line 2, badges on line 3 with a branch, quiet entry is one muted line, wide names keep the age in place, rename in a grouped entry; update `sidebar_title_counts_agents`
  - done: `cargo test -p octo-tui view::tests`

--- session cut: octo-tui -> octo ---

- [ ] 4. Make the grouped sidebar the default
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo/src/config.rs` | read: `crates/octo-tui/src/app.rs:405-413`, `:538`, `crates/octo/src/config.rs:21-22`, `:178-183`, `:284-291`
  - contract: `#[default]` moves to `Attention`; `App::new` uses `SidebarOrder::Created`; a config without `sidebar_order` gives `Attention`
  - done: `cargo test -p octo sidebar_order && cargo test -p octo-tui`

## Fresh session
- [ ] 5. Check by hand with `OCTO_SESSION=sidebar-check`: several shells and one `claude`, at 120x32 and 80x15. Run `ls` (the row must stay), `sleep 1; seq 5` loops (the row moves once), prefix `S`, clicks, rename. Then `cargo run -p octo -- --session sidebar-check kill-server --forget`
  - done: rows don't jump while typing, or `GROUP_HOLD_MS` is adjusted
- [ ] 6. Write `docs/decisions/0032-grouped-sidebar.md` from `git diff` + `PLAN.md`; mark 0017 and 0021 as amended; update `docs/agents.md:352`, `:381-382`, and the links in `docs/architecture.md`
  - done: records shipped behavior and deviations from `PLAN.md`; `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
