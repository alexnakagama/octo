# Tasks: Welcome screen and dialogs
Status: not started

- [ ] 1. Open the agent list with Enter when the workspace is empty
  - edit: `crates/octo-tui/src/app.rs` | read: `crates/octo-tui/src/app.rs:385-397`, `:1742-1785`, `:2459-2482`
  - contract: `fn open_spawn(&mut self)` — flashes if no profiles; shared with prefix `c`
  - contract: `pub fn workspace_empty(&self) -> bool` — true when `current_panes()` yields nothing
  - contract: in `on_key_normal`, unmodified Enter with `workspace_empty()` calls `open_spawn`; returns no actions
  - test: `welcome_enter_opens_the_agent_list` (after Esc; in an empty second workspace; not with a pane)
  - done: `cargo test -p octo-tui welcome_enter`
- [ ] 2. Replace `draw_empty` with the welcome screen
  - edit: `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/view.rs:332-392`, `:672-687`, `:1203-1241`, `:2032-2066`
  - contract: `const LOGO: [&str; N]`, every line ASCII; center it as one block, not line by line
  - contract: `fn spawn_items(app: &App) -> Vec<ListItem<'static>>` — shared with `draw_spawn_menu`
  - contract: `fn draw_welcome(f: &mut Frame, app: &App, main: Rect)` — drawn when `app.workspace_empty()`
  - contract: Spawn shows list, worktree on/off and keys; Normal shows `enter` and prefix hints; no profiles says so
  - contract: `draw_spawn_menu` popup only when `!app.workspace_empty()`
  - test: `welcome_lists_agents`, `welcome_drops_the_logo_when_short`, `welcome_fits_a_tiny_screen`, `welcome_shows_in_an_empty_workspace`
  - done: `cargo test -p octo-tui welcome_`
- [ ] 3. Draw confirmations as a centered dialog
  - edit: `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/view.rs:415-425`, `:831-863`, `:936-939`, `:1526-1575`, `:1842-1856`
  - contract: `struct ConfirmText { title: &'static str, lines: Vec<String>, verb: &'static str, color: Color }`
  - contract: `fn confirm_text(app: &App, pending: Pending) -> ConfirmText` — replaces `confirm_prompt`; keeps the "agent is working" warning
  - contract: merge and discard show the branch, plus `+I −D` when `changes` is known
  - contract: `fn draw_confirm(f: &mut Frame, app: &App, pending: Pending)` — fits the screen; long names use `truncate`, branches `truncate_start`
  - contract: status line shows `y <verb>  esc cancel` instead of the question
  - test: rewrite `status_line_asks_before_merging_or_discarding` as `confirm_asks_before_merging_or_discarding`; add `confirm_colors_destructive_actions`, `confirm_fits_a_tiny_screen`
  - done: `cargo test -p octo-tui confirm_`
- [ ] 4. Fade the background behind centered overlays (after: 2, 3)
  - edit: `crates/octo-tui/src/view.rs` | read: `crates/octo-tui/src/view.rs:332-392`, `:1915-1930`
  - contract: `fn fades_background(app: &App) -> bool` — modes per `PLAN.md`; false for Spawn on the welcome screen
  - contract: `fn fade(buf: &mut Buffer, area: Rect, theme: &Theme)` — sets fg to `muted`, removes `BOLD`, keeps bg and symbols
  - contract: in `draw`, runs after panes and dividers and before any overlay; skips `areas.status`
  - test: `fade_mutes_panes_behind_a_dialog`, `fade_skips_the_theme_picker_and_status_line`
  - done: `cargo test -p octo-tui fade_`
- [ ] 5. Check it by hand and run the full suite (after: 4)
  - check with `--session polish` and a scratch `XDG_RUNTIME_DIR`: each preset; 80x24 and about 40x10; Esc then Enter on the welcome screen; merge, discard and quit dialogs; then `kill-server --forget`
  - done: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`

## Fresh session
- [ ] 6. Write `docs/decisions/0023-welcome-and-dialogs.md` from `git diff` + `PLAN.md`; link it in `docs/architecture.md:3-20`; move this plan to `docs/plans/archive/welcome-and-dialogs.md`
  - done: records shipped behavior and deviations from `PLAN.md`
