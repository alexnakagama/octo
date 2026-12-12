# Tasks: PR tracking
Status: not started

- [ ] 1. Add the status types and bump the protocol
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs`; mechanical `pr_status: None` (keeps the workspace compiling): `octo-core/src/engine.rs:547`, `octo-server/src/notify.rs:163`, `octo-tui/src/app.rs:2465,2492`, `octo-tui/src/view.rs:2036,2082,3016`, `octo/src/main.rs:781` | read: `messages.rs:128-192`
  - contract: `PrState`, `PrChecks`, `PrStatus`, `PrTrouble` as in PLAN; `PROTOCOL_VERSION = 14`
  - contract: `PrStatus::trouble(&self) -> Option<PrTrouble>` — open PRs only; failed checks win
  - contract: `PrStatus::new_trouble(&self, before: Option<&PrStatus>) -> Option<PrTrouble>` — each kind fires on its own edge
  - contract: `PaneInfo::needs_attention(&self) -> bool` — waiting, or trouble while not working/exited
  - done: `cargo test -p octo-protocol && cargo check --workspace --all-targets`
- [ ] 2. Query a PR's status
  - edit: `crates/octo-core/src/pr.rs` | read: `pr.rs:178-200,240-318,368-441`
  - contract: `pub(crate) fn status(gh: &Path, wt: &Worktree, pr: &PullRequest) -> Result<(PrStatus, String), WorktreeError>` — the String is `headRefOid`
  - contract: checks come from `CheckRun` (status, conclusion) and `StatusContext` (state); skipped and neutral pass
  - contract: the fake `gh` must also branch on `$1`: `api graphql` prints file `graphql`, `run view` prints file `joblog`
  - done: `cargo test -p octo-core pr::`
- [ ] 3. Poll from the engine
  - edit: `crates/octo-core/src/engine.rs`, `crates/octo-core/src/pane.rs` | read: `engine.rs:718-842,1016-1036,1775-1823`, `pane.rs:40-90`
  - contract: `pub fn refresh_prs(&self)` — blocking; skips merged and publishing panes; no lock during `gh`
  - contract: publish `PaneUpdated` only on change, under the `panes` then pane lock as in `measure`; `open_pr` and `set_pr` reset `pr_status`
  - done: `cargo test -p octo-core refresh_prs && cargo test -p octo-core open_pr`
- [ ] 4. Fetch failing logs and review comments
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-core/src/pr.rs`, `crates/octo-core/src/engine.rs` | read: `pr.rs:240-318`
  - contract: `PrFeedback`, `CheckFailure`, `ReviewNote` as in PLAN (types only, no messages yet)
  - contract: `pr::feedback(gh: &Path, wt: &Worktree, pr: &PullRequest) -> Result<PrFeedback, WorktreeError>` — `gh run view --job <id> --log-failed`; a failed log gives `None`
  - contract: `Engine::pr_feedback(&self, pane: PaneId) -> Result<PrFeedback, CoreError>`; limits as in PLAN, cut on char boundaries
  - done: `cargo test -p octo-core feedback`
- [ ] 5. Clean up after a merge (after: 2)
  - edit: `crates/octo-core/src/engine.rs` | read: `engine.rs:670-696,797-805,1037-1058`, `worktree.rs:214-218,543-580`
  - contract: `Engine::clean_up_pr(&self, pane: PaneId) -> Result<String, CoreError>` — `refuse_busy`, fresh status, `is_clean`, `is_ancestor(HEAD, headRefOid)`
  - contract: then `remove` and `worktree::cleanup_merged(wt, head)`, never `discard`; an unknown commit refuses
  - done: `cargo test -p octo-core clean_up_pr`

--- session cut: octo-core -> octo-server ---

- [ ] 6. Add the messages and answer them off the connection
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-server/src/connection.rs`, `crates/octo-tui/src/app.rs` (no-op arm at 991) | read: `connection.rs:54-72,188-194,274-306,328-352`, `octo-server/tests/attach.rs:467-539`
  - contract: `PrFeedback` and `CleanUpPr` reuse the `open_pr` thread and late-reply path on both connection kinds
  - done: `cargo test -p octo-server --test attach pr_` (new test: `CleanUpPr` without a PR answers `Error`)
- [ ] 7. Poll on a timer
  - edit: `crates/octo-server/src/lib.rs` | read: `lib.rs:24-30,86-112` and where `changes` is aborted on shutdown
  - contract: `PR_TICK = 60 s`, `MissedTickBehavior::Delay`; plain thread plus oneshot, awaited before the next tick
  - done: `cargo test -p octo-server`
- [ ] 8. Notify about trouble while detached
  - edit: `crates/octo-server/src/notify.rs`, `crates/octo-server/src/lib.rs` | read: `notify.rs:50-72,118-287`, `lib.rs:297-335`
  - contract: `Watcher::observe(..) -> Option<Reason>`, `Reason { Waiting, Pr(PrTrouble) }`; trouble skips the 10 s cooldown
  - contract: `command(&Notifier, &PaneInfo, Reason)`; body `<name>: CI failed on PR #7` or `<name>: changes requested on PR #7`
  - done: `cargo test -p octo-server notify`

--- session cut: octo-server -> octo-tui ---

- [ ] 9. Put trouble in the attention queue and notify while attached
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:539-560,680-693,828-859,1155-1173,1361-1396`
  - contract: `PaneInfo::needs_attention` in `waiting_in`, `waiting_count`, `waiting_by_age`; order: permission, waiting, trouble
  - contract: `update` also fires on `new_trouble`; `refuses_review` keeps checking `AgentState`
  - done: `cargo test -p octo-tui attention`
- [ ] 10. Show the status
  - edit: `crates/octo-tui/src/view.rs`, `crates/octo/src/main.rs` | read: `view.rs:654-728,1136-1152,1862-1877,2370-2415`, `main.rs:548-600`
  - contract: `#7` plus a glyph, not color alone: `…` pending, `✓` passing, `✗` failing, `±` changes requested, `merged`/`closed`
  - contract: the merge/discard dialog says "stays open" only for an open or unknown PR; `octo ls` gets a `PR` column
  - done: `cargo test -p octo-tui pr && cargo test -p octo ls_row`
- [ ] 11. Preview and send feedback with `Ctrl-B f`
  - edit: `crates/octo-tui/src/review.rs`, `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` | read: `review.rs:330-387`, `app.rs:764-788,1000-1045,1430-1445,2119-2136,2314-2330`, `view.rs:361-437,969-1036,1220-1290,1417-1445`
  - contract: `review::pr_prompt(pr: &PullRequest, feedback: &PrFeedback) -> String` — strips control characters except `\n` and `\t`
  - contract: `Mode::PrPreview` with the text and scroll in `App`; Enter sends exactly the text shown, Esc/q cancels
  - contract: a refused paste keeps the preview open; a reply opens it only if that pane is focused in `Mode::Normal`; empty feedback flashes
  - done: `cargo test -p octo-tui pr_` (include a log containing `ESC[201~`)
- [ ] 12. Offer cleanup on a merged PR (after: 11)
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` | read: `app.rs:215-242,2089-2108`, `view.rs:1038-1163`
  - contract: `Pending::CleanUpPr(PaneId)` → `ClientMsg::CleanUpPr`; the dialog names the branch, warns about unsent comments
  - contract: closed, pending, passing or unknown only flashes the status
  - done: `cargo test -p octo-tui clean_up`

## Fresh session
- [ ] 13. Write `docs/decisions/0028-pr-tracking.md` from `git diff` + `PLAN.md`; update `docs/architecture.md` (PR flow, threads, known limits) and `docs/agents.md:189-204,229-292`
  - done: records shipped behavior and deviations from `PLAN.md`; Verify passes
- [ ] 14. Try it on a real PR with `--session pr-test`, then `octo --session pr-test kill-server`
  - done: a failing check shows, notifies, previews and reaches the agent; a merge offers cleanup
