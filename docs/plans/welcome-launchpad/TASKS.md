# Tasks: Welcome launchpad
Status: not started

- [ ] 1. Add the messages and bump `PROTOCOL_VERSION` to 32
  - edit: `crates/octo-protocol/src/messages.rs`, `lib.rs`, `frame.rs` (test) | read: `messages.rs:254-265,680-686,850-857`, `frame.rs:60-114`
  - contract: `ClientMsg::{RepoInfo, GithubInfo} { cwd: String }`
  - contract: `ServerMsg::RepoInfo { cwd: String, info: RepoInfo }`, `ServerMsg::GithubInfo { cwd: String, status: GithubStatus }`
  - contract: `struct RepoInfo { repo: bool, branch: Option<String>, changed: u32, git_missing: bool, missing_profiles: Vec<String> }` (+ `Default`); `branch` is `None` on a detached HEAD
  - contract: `enum GithubStatus { NoRemote, NotInstalled, NotLoggedIn, Unavailable, OpenIssues(u32) }`
  - done: `cargo test -p octo-protocol round_trips`
- [ ] 2. Read the repository and find missing commands
  - edit: `crates/octo-core/src/launch.rs` (new), `lib.rs` | read: `worktree.rs:183-190,572-577,611-630`, `profile.rs:58-95`
  - contract: `pub(crate) fn repo_info(dir: &Path, profiles: &[AgentProfile]) -> RepoInfo` — outside a repo: `repo: false`; `changed` counts porcelain lines
  - contract: `fn on_path(program: &str, path: &OsStr) -> bool` — executable files only; a program with `/` is checked directly; a profile's env `PATH` wins
  - done: `cargo test -p octo-core launch`
- [ ] 3. Read the GitHub status and expose both on `Engine`
  - edit: `crates/octo-core/src/launch.rs`, `engine.rs` | read: `engine.rs:461-466,1976-1984`, `issue.rs:46-88`, `pr.rs:646-655,680-696,778-830`
  - contract: `pub(crate) fn github_status(gh: &Path, dir: &Path) -> GithubStatus` — `NoRemote` without running gh
  - contract: `Engine::repo_info(&self, cwd: &str) -> RepoInfo`, `Engine::github_status(&self, cwd: &str) -> GithubStatus` — bad folder: default / `NoRemote`
  - note: the `Fixture` remote is a local path; the tests add a `github.com` one
  - done: `cargo test -p octo-core launch`
- [ ] 4. Answer both requests off the connection
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` | read: `connection.rs:265-268,356-415`, `attach.rs:795-826`
  - contract: added to `waits_on_network`, `ask_github` and the `OFF_CONNECTION` arm; replies echo `cwd`, never `Error`
  - done: `cargo test -p octo-server --test attach launch_requests`

--- session cut: daemon -> ui ---

- [ ] 5. Request and keep the data in `App`
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:820-893,922-926,1126-1140,1256-1262,1484-1496,3728-3766`
  - contract: `pub launch: Option<Launch>`; `pub struct Launch { pub cwd: String, pub repo: Option<RepoInfo>, pub github: Option<GithubStatus> }`
  - contract: `tick()` queues both requests when `workspace_empty()` and `launch` is `None` or for another folder; `launch` clears when a pane appears and in `open_spawn`; replies for another `cwd` are dropped
  - done: `cargo test -p octo-tui launch`
- [ ] 6. Let the open form on the welcome screen take prefix `I`
  - edit: `crates/octo-tui/src/spawn.rs`, `app.rs` | read: `spawn.rs:45-100`, `app.rs:4020-4027,4075-4110`
  - contract: `SpawnForm.prefixed: bool`, set by the prefix key, cleared by the next key; only when `workspace_empty()` and `form.issues` is empty
  - contract: then `I` closes the form and calls `open_issues()`; with task text it flashes and keeps the form; any other key is swallowed
  - done: `cargo test -p octo-tui prefix_i`
- [ ] 7. Make the octopus blink and obey `animations`
  - edit: `crates/octo-tui/src/logo.rs`, `view.rs` | read: `view.rs:1740-1746,4227-4240`
  - contract: `logo::lines(frame: usize, animate: bool, theme: &Theme)` — eyes `-     -` for 2 frames in every 40, never at frames 0-16; `animate == false` gives the rest pose
  - done: `cargo test -p octo-tui logo`
- [ ] 8. Draw the info and problem rows (after: 5, 7)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1687-1772,2879-2883,4170-4312`
  - contract: `fn launch_line(app: &App, width: usize) -> Option<Line<'static>>` — too narrow: drop issues, then changed, then cut the folder's start; 0 issues or changes are omitted
  - contract: `fn launch_problem(app: &App) -> Option<Line<'static>>` in `theme.warn`, such as `gh is not logged in: run gh auth login`
  - contract: when short, blank rows go first, then logo, tagline, info row, problem row; the form never loses rows to them
  - test: 80x24 shows logo, info row and the whole form; existing `welcome_*` tests pass unchanged
  - done: `cargo test -p octo-tui welcome`

## Fresh session
- [ ] 9. Write `docs/decisions/0082-welcome-launchpad.md` from `git diff` + `PLAN.md`; update `docs/architecture.md`, the README features and its `animations` comment; note the amendment in ADRs 0023 and 0035
  - done: records shipped behavior and deviations; Verify from `CLAUDE.md` passes
