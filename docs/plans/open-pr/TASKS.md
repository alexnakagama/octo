# Tasks: Push a worktree and open a pull request
Status: not started

Paths are relative to `crates/`.

- [ ] 1. Add the wire types and fill in every `PaneInfo` fixture
  - edit: `octo-protocol/src/messages.rs`, `octo-protocol/src/lib.rs`, plus one line `pr: None` after each `base: None`: `octo-core/src/engine.rs:549`, `octo-server/src/notify.rs:173`, `octo-tui/src/view.rs:2025,2074,2958`, `octo-tui/src/app.rs:2451`, `octo/src/main.rs:791`
  - read: `octo-protocol/src/messages.rs:119-128,158-182,284-296`
  - contract: `PullRequest { number: u64, url: String, branch: String }` (`branch` = name on the remote); `PaneInfo.pr: Option<PullRequest>`; `ClientMsg::OpenPr { pane: PaneId, title: Option<String> }` (`None` = push to the known PR; replies `Notice` or `Error`); `PROTOCOL_VERSION = 13`
  - contract: `handle()` gets a temporary `OpenPr` arm returning `Error`, so the workspace compiles
  - done: `cargo test -p octo-protocol && cargo check --workspace --all-targets`
- [ ] 2. Run a command with a timeout (after: 1)
  - edit: `octo-core/src/pr.rs` (new), `octo-core/src/lib.rs` | read: `octo-core/src/worktree.rs:592-627`
  - contract: `fn run(command: Command, input: &str, timeout: Duration) -> Result<String, WorktreeError>` — stdin, stdout and stderr are temp files; polls `try_wait`; kills on timeout
  - contract: sets `GIT_TERMINAL_PROMPT=0`, `GH_PROMPT_DISABLED=1`, `GH_NO_UPDATE_NOTIFIER=1`, `NO_COLOR=1`; a missing program reads "`gh` is not installed"
  - done: `cargo test -p octo-core pr::tests::run_` (success, failure keeps stderr, timeout, missing program)
- [ ] 3. Local step: refuse, commit, collect (after: 2)
  - edit: `octo-core/src/pr.rs`, `octo-core/src/worktree.rs` (make helpers `pub(crate)`) | read: `octo-core/src/worktree.rs:186-217,456-546`
  - contract: `prepare(wt: &Worktree, message: &str) -> Result<Prepared, WorktreeError>`; `Prepared { remote: String, base: String, head: String, subjects: Vec<String>, unpushed_base: u32 }`
  - contract: refuses on no base branch, wrong branch, merge in progress, unmerged files, no remote, nothing to propose
  - contract: `unpushed_base` counts `refs/remotes/<remote>/<base>..<merge base>`; 0 if that ref is missing
  - done: `cargo test -p octo-core pr::tests::prepare_`
- [ ] 4. Network step: push and find or create the PR (after: 3)
  - edit: `octo-core/src/pr.rs` | read: `octo-core/src/worktree.rs:717-775`
  - contract: `publish(gh: &Path, wt: &Worktree, p: &Prepared, title: &str) -> Result<(PullRequest, bool), WorktreeError>` — bool = created, false = adopted
  - contract: `push_again(gh: &Path, wt: &Worktree, p: &Prepared, pr: &PullRequest) -> Result<bool, WorktreeError>` — false = PR no longer open, nothing pushed
  - contract: run in `wt.repo`, which outlives the worktree; `git push <remote> <head>:refs/heads/<name>`, 5 min; `gh pr list --head --state open --json number,url`, `gh pr create --base --head --title --body-file -`, `gh pr view <n> --json state`, 60 s
  - done: `cargo test -p octo-core pr::tests::publish_` (bare repo as remote, shell script as `gh`: creates, adopts, takes `-2` when the name is taken, closed PR, rejected push)
- [ ] 5. `Engine::open_pr`, saved and restored (after: 4)
  - edit: `octo-core/src/engine.rs`, `octo-core/src/manifest.rs` | read: `octo-core/src/engine.rs:35-58,332-346,537-553,688-715,921-933`, `octo-core/src/manifest.rs:44-58`
  - contract: `Engine::open_pr(&self, pane: PaneId, title: Option<&str>) -> Result<String, CoreError>`; `EngineConfig.gh: PathBuf` (default `gh`)
  - contract: lock `merging` around `prepare` only; in-flight flag cleared on every exit path; no pane lock held during git or `gh`
  - contract: sets or clears `info.pr`, sends `PaneUpdated` as `measure` does; notices: `opened PR #N: <url>`, `pushed to PR #N: <url>`, plus `(includes K unpushed commits of <base>)`
  - contract: `SavedPane.pr: Option<PullRequest>` with `#[serde(default)]`; old files still load
  - done: `cargo test -p octo-core open_pr && cargo test -p octo-core manifest::tests::`

--- session cut: octo-core -> octo-server ---

- [ ] 6. Answer `OpenPr` without blocking the connection (after: 5)
  - edit: `octo-server/src/connection.rs`, `octo-server/tests/attach.rs` | read: `octo-server/src/connection.rs:48-62,261-316`, `octo-server/tests/attach.rs:340-405`
  - contract: `Attached` gets an `mpsc` channel for late replies and a third `select!` arm; Control awaits a oneshot; both run `open_pr` on a `std::thread`
  - done: `cargo test -p octo-server --test attach open_pr` (a slow `pre-push` hook on a local bare remote: a later `CreateWorkspace` is answered first)

--- session cut: octo-server -> octo-tui ---

- [ ] 7. Prefix `P`: prompt, then send (after: 1)
  - edit: `octo-tui/src/app.rs`, `octo-tui/src/view.rs` | read: `octo-tui/src/app.rs:202-211,263-268,1517-1573,2278-2307`, `octo-tui/src/view.rs:1282-1294,1404-1428`
  - contract: `PromptFor::PullRequest(PaneId)`, input prefilled with the pane name; empty title sends nothing; label `PR title (commits and pushes everything)`
  - contract: `info.pr` set: send `title: None` at once, no prompt. Both flash `pushing…`. Help lists `("P", "pull request")` under Review
  - done: `cargo test -p octo-tui pull_request`
- [ ] 8. Show `#N` and warn in the dialogs (after: 7)
  - edit: `octo-tui/src/view.rs` | read: `octo-tui/src/view.rs:654-712,1029-1071,1847-1876,2051-2085`
  - contract: sidebar ` #N` in `muted`, after the base status, dropped when there is no room; card shows it before `+I −D`
  - contract: merge and discard dialogs add `PR #N stays open on GitHub.`
  - done: `cargo test -p octo-tui shows_the_pr`

## Fresh session
- [ ] 9. Write `docs/decisions/0027-open-pr.md` from `git diff` + `PLAN.md`; update `docs/architecture.md` (ADR list, worktree review, known limits), `docs/agents.md` (Reviewing changes) and the `Amended by` line of ADR 0006
  - done: records shipped behavior and deviations from `PLAN.md`; the Verify command in `CLAUDE.md` passes
