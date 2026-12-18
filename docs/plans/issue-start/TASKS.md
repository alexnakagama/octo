# Tasks: start agents from GitHub issues
Status: not started

- [ ] 1. Add issue types and messages to the protocol
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` | read: `messages.rs:375-460`, `:504-600`, `:732-790`
  - contract: `pub struct IssueSummary { number: u64, title: String, labels: Vec<String>, assignees: Vec<String>, updated: String }`; `SpawnRequest.issue: Option<u64>` (default `None` in `SpawnRequest::profile`); `PaneInfo.issue: Option<u64>`; `ClientMsg::ListIssues { cwd: Option<String> }`; `ServerMsg::Issues { issues: Vec<IssueSummary> }`; `PROTOCOL_VERSION = 31`
  - done: `cargo test -p octo-protocol`

--- session cut: protocol -> core ---

- [ ] 2. Let `run_gh` run in any directory
  - edit: `crates/octo-core/src/pr.rs` | read: `pr.rs:630-660`
  - contract: `pub(crate) fn run_gh_in(gh: &Path, dir: &Path, args: &[&str], input: &str) -> Result<String, WorktreeError>`; `run_gh` calls it with `wt.repo`; `parse` becomes `pub(crate)`
  - done: `cargo test -p octo-core pr::tests`
- [ ] 3. Add `issue` module: list, fetch, prompt
  - edit: `crates/octo-core/src/issue.rs` (new), `crates/octo-core/src/lib.rs` | read: `pr.rs:129-190` (gh JSON + parse pattern), `pr.rs:718-830` (fake-gh test harness)
  - contract: `pub(crate) fn list(gh: &Path, dir: &Path) -> Result<Vec<IssueSummary>, WorktreeError>` (`gh issue list --state open --limit 100 --json …`); `pub(crate) fn fetch(gh, dir, number: u64) -> Result<Issue, WorktreeError>` (`gh issue view N --json number,title,body,url,comments`); `pub(crate) fn prompt(issue: &Issue, note: Option<&str>) -> String` — last 5 comments only, body capped at 20 000 chars; `pub(crate) fn slug(issue: &Issue) -> String` → `issue-142-fix-login-redirect` (title part ≤ 40 chars)
  - done: `cargo test -p octo-core issue::tests`
- [ ] 4. Spawn from an issue and remember it on the pane
  - edit: `crates/octo-core/src/engine.rs`, `crates/octo-core/src/manifest.rs` | read: `engine.rs:458-500`, `manifest.rs:49-80`
  - contract: `Engine::spawn` with `req.issue = Some(n)`: fetch **before** locking workspaces, set `worktree = true`, name = `issue::slug` unless `req.name` given, prompt = `issue::prompt(&issue, req.prompt.as_deref())`; set `info.issue`; `SavedPane.issue: Option<u64>` with `#[serde(default)]`, restored into `info.issue`; `pub fn list_issues(&self, cwd: Option<&str>) -> Result<Vec<IssueSummary>, CoreError>`; gh failure → `CoreError`, no pane created
  - done: `cargo test -p octo-core spawn_from_issue`
- [ ] 5. Add `Closes #N` to the pull request body
  - edit: `crates/octo-core/src/pr.rs`, `crates/octo-core/src/engine.rs` | read: `pr.rs:129-175`, `engine.rs:1149-1200`
  - contract: `publish(gh, wt, p, title, issue: Option<u64>)`; body ends with `\nCloses #N\n` when `Some`; `open_pr` passes `info.issue`; `push_again` unchanged
  - done: `cargo test -p octo-core open_pr`

--- session cut: core -> server/cli ---

- [ ] 6. Serve `ListIssues` and issue spawns off the connection
  - edit: `crates/octo-server/src/connection.rs` | read: `connection.rs:184-195`, `:355-400`
  - contract: `waits_on_network` also matches `ListIssues` and `Spawn(req) if req.issue.is_some()`; `ask_github` answers `ListIssues` → `ServerMsg::Issues` / `Error`, issue `Spawn` → `Spawned` / `Error`
  - done: `cargo test -p octo-server --test attach issue`
- [ ] 7. Add `octo new --issue N`
  - edit: `crates/octo/src/main.rs` | read: `main.rs:60-78`, `:260-272`, `:600-620`
  - contract: `issue: Option<u64>` (`--issue`) on `Cmd::New`; sets `req.issue` and `worktree = true`; `-p` becomes the note
  - done: `cargo test -p octo new_`

--- session cut: server/cli -> tui ---

- [ ] 8. Issue picker model and view
  - edit: `crates/octo-tui/src/issues.rs` (new), `crates/octo-tui/src/lib.rs` | read: `palette.rs:12-80`, `app.rs:2267-2320` (theme picker)
  - contract: `pub struct IssuePicker { issues: Vec<IssueSummary>, query: String, selected: usize, chosen: BTreeSet<u64>, loading: bool }`; `visible() -> Vec<&IssueSummary>` filtered with `palette::score` over number/title/labels; `toggle()`; `move_by(i32)`; render shows `#N title  labels`, a mark on chosen rows, "loading issues…" and empty states
  - done: `cargo test -p octo-tui issues`
- [ ] 9. Wire the picker into the app
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/commands.rs` | read: `commands.rs:6-70`, `:168-300`, `app.rs:140-200`, `app.rs:1322-1340`, `app.rs:2632-2660`, `app.rs:3778-3870`
  - contract: `Command::Issues` with key `'I'` in GROUPS; `Mode::Issues(IssuePicker)`; opening sends `ClientMsg::ListIssues { cwd }` (focused pane's cwd); `on_server(ServerMsg::Issues)` fills the picker, `Error` closes it with a flash; Space toggles, Esc closes, Enter → task 10
  - done: `cargo test -p octo-tui issue_picker`
- [ ] 10. Start the chosen issues from the spawn form
  - edit: `crates/octo-tui/src/spawn.rs`, `crates/octo-tui/src/app.rs` | read: `spawn.rs:18-140`, `app.rs:3695-3720`
  - contract: `SpawnForm.issues: Vec<u64>`; when non-empty: title "Start from #142, #150", prompt field labelled "note (optional)", worktree locked on; submit emits one `ClientMsg::Spawn` per issue with `issue: Some(n)`; sidebar/card show `#N` from `PaneInfo.issue`
  - done: `cargo test -p octo-tui spawn`

## Fresh session
- [ ] 11. Write `docs/decisions/0079-start-from-issues.md` from `git diff` + `PLAN.md`; add the feature, `Ctrl-B I` and `--issue` to `README.md`
  - done: records shipped behavior and deviations from `PLAN.md`; then run Verify (`cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`)
