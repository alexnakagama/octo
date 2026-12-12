# Tasks: New agent dialog
Status: not started

- [ ] 1. Check by hand that the real agents accept a multi-line initial prompt (needs the user's logins; uses a few tokens)
  - edit: none | read: `crates/octo-core/src/profile.rs:57-75`, `docs/decisions/0010-initial-prompt.md:27-57`
  - contract: `octo --session plan-test new claude -p $'say hi\nthen stop'`, same for `codex`; the agent starts on both lines
  - done: `octo --session plan-test capture <pane>` shows the prompt; then `octo --session plan-test kill-server --forget`
- [ ] 2. Add the pure form
  - edit: `crates/octo-tui/src/spawn.rs` (new), `crates/octo-tui/src/lib.rs` (`mod spawn;`) | read: `crates/octo-tui/src/split.rs:16-30`
  - contract: `enum Field { Task, Agent, Name, Worktree }` with `next()`/`prev()`, wrapping
  - contract: `struct SpawnForm { task: String, profile: usize, name: Option<String>, worktree: bool, field: Field, split: Option<(PaneId, Dir)> }`; `name` is `None` until edited
  - contract: `SpawnForm::new(profile: usize, worktree: bool, split: Option<(PaneId, Dir)>) -> Self`, on `Field::Task`
  - contract: `suggest_name(task: &str) -> Option<String>` — lowercase words joined by `-`, skips a/an/the/to/and, max 4 words and 28 chars, `None` if no word
  - contract: `name(&self) -> Option<String>` — edited and non-blank, else suggested; `prompt(&self) -> Option<String>` — trimmed, `None` if blank
  - contract: `type_char(char)`, `backspace()`, `newline()` (task only), `paste(&str)` — CRLF/CR to LF, drops controls except LF/tab; flattened in Name; from Agent/Worktree goes to the task. First edit of Name starts from the suggestion
  - done: `cargo test -p octo-tui spawn::`
- [ ] 3. Drive the form from `App` (after: 2)
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` (only what compiling needs) | read: `app.rs:132-150`, `app.rs:545-600`, `app.rs:1046-1056`, `app.rs:1945-2000`, `app.rs:2756-2766`, `app.rs:2931-3040`
  - contract: `Mode::Spawn` (unit); `App.spawn: Option<SpawnForm>`, `Some` exactly while in that mode; `App.spawn_worktree: bool`
  - contract: `open_spawn(&mut self, profile: usize, split: Option<(PaneId, Dir)>)`; also used by `App::new` for an empty session
  - contract: `spawn_request(&self, form: &SpawnForm) -> Option<SpawnRequest>` fills `name`, `prompt`, `worktree`; cwd and workspace as now
  - contract: `on_key_spawn(&mut self, key: KeyEvent)`, keys as in PLAN; Ctrl/Alt chars never typed; `on_paste` calls `SpawnForm::paste`
  - contract: sending sets `spawn_worktree`, and `pending_split` only if `form.split` is `Some`; Ctrl-N then clears task, name and split
  - done: `cargo test -p octo-tui spawn` (update the tests at `app.rs:3495-3548`; add task, newline, paste, Ctrl-N, remembered worktree)
- [ ] 4. Bring the form back when a start fails (after: 3)
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:1046-1056`, `app.rs:1168-1173`, `app.rs:3267-3280`
  - contract: `sent_spawns: VecDeque<SpawnForm>`; `Spawned` pops the front; `Error` pops it and reopens it, with its split, if the mode is `Normal` or the open form has no task and no name; otherwise only the flash
  - done: `cargo test -p octo-tui spawn_error`
- [ ] 5. Open the form from the split picker (after: 3)
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` | read: `app.rs:2951-3010`, `app.rs:3205-3310`, `view.rs:2258-2313`
  - contract: `Mode::SplitPick { dir, selected }`; `SplitChoice::New(i)` calls `open_spawn(i, Some((at, dir)))`; `w` does nothing; Esc in the form leaves the layout as it was
  - done: `cargo test -p octo-tui split_pick`

--- session cut: app state -> drawing ---

- [ ] 6. Draw the dialog (after: 5)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:483-498`, `view.rs:557-602`, `view.rs:1796-1815`, `view.rs:2215-2256`, `review.rs:437-456`
  - contract: `spawn_form_lines(app: &App, form: &SpawnForm, width: usize, height: usize) -> Vec<Line<'static>>`, shared with task 7; the task is wrapped with `review::wrap`, shows its last 6 rows at most and `▏` at the end
  - contract: the focused field's label is `accent`; a suggested name and the profile-name fallback are `muted`; agents scroll sideways to keep the chosen one visible
  - contract: when short, drop blank rows, then unfocused fields; the focused field always shows
  - contract: 64-column popup titled ` new agent `, ` new agent · split right/down ` for a split; status line `enter start  ^J new line  tab next field  ^N start another  esc cancel`
  - done: `cargo test -p octo-tui draws_the_spawn_dialog`
- [ ] 7. Build the form into the welcome screen (after: 6)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1276-1368`, `view.rs:2846-2933`
  - contract: the form replaces list and footer, left-aligned in a centered block of at most 60 columns, no `╭`; logo, then tagline, go first when short; remove `spawn_items` and `draw_spawn_menu`
  - done: `cargo test -p octo-tui welcome` (update `welcome_lists_agents`, `welcome_fits_a_tiny_screen`)
- [ ] 8. Try it in a real terminal (after: 7)
  - edit: none
  - done: in `--session plan-test`: Ctrl-J and a multi-line paste, Ctrl-N twice, a new agent in a split, worktree on outside a repo brings the form back; then the Verify command from `CLAUDE.md` passes

## Fresh session
- [ ] 9. Write `docs/decisions/0034-new-agent-dialog.md` from `git diff` + `PLAN.md`; note the amendment in ADRs 0005, 0018 and 0023; link it from `docs/architecture.md`; add the dialog to `docs/agents.md:92-100`, including how line breaks reach shell and config profiles
  - done: records shipped behavior and deviations from `PLAN.md`
