# Tasks: update from base
Status: not started

- [ ] 1. Compute the baseline live and use it wherever `wt.base` is compared
  - edit: `crates/octo-core/src/worktree.rs` | read: same file `:20-30`, `:186-250`, `:302-319`, `:345-392`
  - contract: `fn current_base(wt: &Worktree, dir: &Path, tip: &str) -> String` — merge-base of `refs/heads/<base_branch>` and `tip`
  - contract: in the worktree, `tip` is `MERGE_HEAD` if it exists and is an ancestor of the base branch, else `HEAD`
  - contract: falls back to `wt.base` if detached, git fails, or `wt.base` isn't an ancestor of the result (base rewritten)
  - contract: used by `diff_stat`, `diff`, `cleanup` and `squash_merge`; the last two run in `wt.repo` with the branch as `tip`
  - test: after merging base into the worktree, stat and diff show only the agent's changes, also mid-conflict
  - done: `cargo test -p octo-core worktree`

- [ ] 2. Add update and status, and make `squash_merge` conflict-aware (after: 1)
  - edit: `crates/octo-core/src/worktree.rs` | read: same file `:31-41`, `:345-400`, `:550-625`, `:777-870`
  - contract: `WorktreeError::Conflict(Vec<String>)`; `fn unmerged(dir: &Path) -> Result<Vec<String>, WorktreeError>` (`diff --name-only --diff-filter=U`, keep git's quoting of control characters)
  - contract: `pub(crate) fn behind(wt: &Worktree) -> Result<u32, WorktreeError>` — `HEAD..refs/heads/<base>`; 0 when detached
  - contract: `pub(crate) fn update(wt: &Worktree, message: &str) -> Result<u32, WorktreeError>` — commits merged; 0 = up to date, nothing committed
  - contract: `update` refuses on detached base, wrong branch or `MERGE_HEAD` present; conflict → `Conflict(files)`, markers kept; any other merge failure → `merge --abort`
  - contract: `squash_merge` refuses on unmerged files before `add --all`; commits if dirty **or** `MERGE_HEAD` exists; its own conflict → `Conflict(files)`, read before `reset --merge`
  - test: clean, up to date, conflict, resolve then squash, refused while unmerged, main checkout untouched
  - done: `cargo test -p octo-core worktree`

- [ ] 3. Extend the protocol and fix every `PaneInfo` constructor
  - edit: `crates/octo-protocol/src/{messages,lib}.rs`; mechanical `base: None`: `octo-core/src/engine.rs:535`, `octo-server/src/notify.rs:163`, `octo-tui/src/view.rs:1834,1878,2675`, `octo-tui/src/app.rs:2338,2363`, `octo/src/main.rs:781`
  - read: `crates/octo-protocol/src/messages.rs:111-171`, `:269-279`, `:362-371`
  - contract: `struct BaseStatus { branch: String, behind: u32, conflicts: Vec<String> }`; `PaneInfo.base: Option<BaseStatus>` (None until measured, or detached)
  - contract: `ClientMsg::Update { pane: PaneId }`; `ServerMsg::{UpdateConflict, MergeConflict} { pane: PaneId, files: Vec<String> }`; `PROTOCOL_VERSION = 12`
  - contract: new match arms may be stubs until tasks 5 and 7
  - done: `cargo check --workspace --all-targets`

- [ ] 4. Add `Engine::update` and measure the base status (after: 2, 3)
  - edit: `crates/octo-core/src/engine.rs` | read: same file `:91-125`, `:645-713`, `:880-890`, `:1481-1530`
  - contract: `pub fn update(&self, pane: PaneId) -> Result<String, CoreError>` — takes `merging`; refuses `Working` and exited; returns the notice
  - contract: `CoreError::Conflict { files: Vec<String> }`, returned by `update` and `merge`; the pane keeps running in both
  - contract: `refresh_changes` also sets `info.base`, with one `PaneUpdated` if either field changed; `update` refreshes that pane at once
  - done: `cargo test -p octo-core engine`

- [ ] 5. Handle `Update` and conflict replies in the daemon (after: 4)
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` | read: `connection.rs:151-173`, `:250-256`; `attach.rs:295-404`
  - contract: `CoreError::Conflict` → `UpdateConflict` for `Update`, `MergeConflict` for `Merge`; other results unchanged
  - test: two worktrees edit one line; merge A; merge B → `MergeConflict`; update B → `UpdateConflict`; resolve and commit; merge B → `Notice`
  - done: `cargo test -p octo-server --test attach worktree`

--- session cut: daemon -> tui ---

- [ ] 6. Extract the paste path and write the conflict prompt
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/review.rs` | read: `app.rs:233-245`, `:698-758`, `:4250-4310`; `review.rs:332-370`
  - contract: `fn paste_to_agent(&mut self, pane: PaneId, text: &str) -> Option<Action>` — None after flashing a refusal; `send_review` uses it and behaves as before
  - contract: `pub fn conflict_prompt(base: &str, files: &[String]) -> String` — keep both sides' intent, run the tests, `git add`, `git commit --no-edit`; don't abort the merge
  - done: `cargo test -p octo-tui review`

- [ ] 7. Wire prefix `u`, the two confirmations and the conflict replies (after: 6)
  - edit: `crates/octo-tui/src/app.rs` | read: same file `:213-231`, `:890-900`, `:2020-2043`, `:2188-2203`, `:4353-4380`
  - contract: `Pending::{Update(PaneId), Resolve(PaneId)}`; `y` on `Update` sends `ClientMsg::Update`, `y` on `Resolve` pastes the prompt
  - contract: `u` → `Confirm(Resolve)` if `base.conflicts` isn't empty, else sends `Update` directly
  - contract: `MergeConflict` → `Confirm(Update)`, `UpdateConflict` → `Confirm(Resolve)`, only in `Mode::Normal` with that pane focused; otherwise, and for shells, a flash naming the files
  - contract: `UpdateConflict` stores `files` in the pane's `info.base`, as `PaneUpdated` may arrive later
  - done: `cargo test -p octo-tui app`

- [ ] 8. Show the behind count, conflicts, dialogs and key hint (after: 7)
  - edit: `crates/octo-tui/src/view.rs` | read: same file `:645-675`, `:1007-1050`, `:1341-1358`, `:1665-1680`, `:1869-1900`, `:2361-2390`, `:2499-2505`
  - contract: the sidebar adds ` ↓N` when behind > 0, or ` conflict` in `theme.error` instead; dropped before `+I −D` if too narrow
  - contract: `confirm_text` for `Update` ("update from <base>") and `Resolve` ("send conflicts to agent", up to 3 files, then "and N more")
  - contract: `("u", "update")` in the Review key group
  - done: `cargo test -p octo-tui view`

## Fresh session
- [ ] 9. Write `docs/decisions/0025-update-from-base.md` from `git diff` + `PLAN.md`; update the docs
  - edit: also `docs/architecture.md` (ADR list, Worktree review, Known limits), `docs/agents.md` (Reviewing changes), "Amended by" in ADR 0006
  - done: records shipped behavior and deviations; Verify from `CLAUDE.md` passes; plan moved to `docs/plans/archive/update-from-base.md`
