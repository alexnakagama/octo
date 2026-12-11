# Tasks: review and merge agent worktrees
Status: not started

- [ ] 1. Add protocol types and bump the version
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs:16`, `crates/octo-server/src/connection.rs:87-122`
  - read: `messages.rs:86-97` (PaneInfo), `:138-161` (ClientMsg), `:164-203` (ServerMsg)
  - contract: `pub struct DiffStat { pub files: u32, pub insertions: u32, pub deletions: u32 }` (Debug, Clone, Copy, PartialEq, Eq, serde); `PaneInfo.changes: Option<DiffStat>`; `ClientMsg::{Diff{pane}, Merge{pane}, Discard{pane}}`; `ServerMsg::Diff{pane, text: String, truncated: bool}`; `PROTOCOL_VERSION = 3`. connection.rs: the new arms temporarily return `ServerMsg::Error`. Fix every `PaneInfo {..}` literal (`changes: None`).
  - done: `cargo build --workspace --all-targets && cargo test -p octo-protocol`

- [ ] 2. Record the base branch and compute diff stat and diff text
  - edit: `crates/octo-core/src/worktree.rs` | read: `worktree.rs:14-22`, `:36-62`, `:102-122`, tests `:190-230`
  - contract: `Worktree.base_branch: Option<String>` (None on a detached HEAD); `pub(crate) fn diff_stat(wt: &Worktree) -> Result<DiffStat, WorktreeError>` (`diff --numstat <base>` + `ls-files --others --exclude-standard`; binary `-` counts 0 lines); `pub(crate) fn diff(wt: &Worktree, max: usize) -> Result<(String, bool), WorktreeError>` (patch, then "untracked: <path>" lines; cut at a char boundary).
  - done: `cargo test -p octo-core worktree`

- [ ] 3. Add squash merge and discard
  - edit: `crates/octo-core/src/worktree.rs` | read: `worktree.rs:63-100` (Cleanup, cleanup)
  - contract: `pub(crate) fn squash_merge(wt: &Worktree, message: &str) -> Result<(), WorktreeError>`. Errors without touching anything if: base_branch None; main checkout (`wt.repo`) not on base_branch or `status --porcelain` (untracked=normal) not empty; `rev-list --count <base>..<branch>` is 0 after committing work left in the worktree. A conflict → `reset --merge`, then Err. `pub(crate) fn discard(wt: &Worktree) -> Result<(), WorktreeError>` (`worktree remove --force` + `branch -D`). Add `cleanup_merged(wt) -> Cleanup` (no `--force`, then `branch -D`).
  - tests: merge with commits + uncommitted file lands one commit on base; refuses on a dirty main checkout; conflict leaves the main checkout clean; discard removes a dirty worktree and its branch.
  - done: `cargo test -p octo-core worktree`

- [ ] 4. Add Engine methods for diff, merge, discard and stats refresh
  - edit: `crates/octo-core/src/engine.rs` | read: `engine.rs:295-320` (close/remove), `:334-343` (tick), `pane.rs:26-62`
  - contract: `pub fn diff(&self, pane: PaneId) -> Result<(String, bool), CoreError>`; `pub fn merge(&self, pane: PaneId) -> Result<String, CoreError>` (squash_merge while running, then `remove` + `cleanup_merged`, returns notice text); `pub fn discard(&self, pane: PaneId) -> Result<String, CoreError>`; `pub fn refresh_changes(&self)` (blocking: compute stats with no lock held, then set `info.changes` under the pane lock and emit `PaneUpdated` only when it changed). A pane without a worktree → `CoreError::Worktree("pane has no worktree")`.
  - done: `cargo test -p octo-core engine`

--- session cut: core -> server ---

- [ ] 5. Wire the server handlers and the stats timer
  - edit: `crates/octo-server/src/connection.rs:87-122`, `crates/octo-server/src/lib.rs:54-62`
  - contract: Diff → `ServerMsg::Diff`; Merge/Discard → `ServerMsg::Notice{message}` on Ok, `Error` on Err (same as Close at :103). A second task with a 2 s interval runs `spawn_blocking(refresh_changes).await` (no overlap) and is aborted next to `ticker` (:89).
  - done: `cargo test -p octo-server`

- [ ] 6. Add an end-to-end merge test
  - edit: `crates/octo-server/tests/attach.rs` | read: `attach.rs:16-40` (start_server), `:185-230` (worktree test)
  - contract: spawn with worktree; the shell writes a file; receive `PaneUpdated` with `changes.files == 1`; `Diff` contains the file; `Merge` → `Notice` + `PaneRemoved`; the base branch has the file in one new commit.
  - done: `cargo test -p octo-server --test attach`

--- session cut: server -> tui ---

- [ ] 7. Add the diff view and confirmation to the App
  - edit: `crates/octo-tui/src/app.rs` | read: `app.rs:36-60`, `:198-245` (on_server), `:332-392` (on_key, scroll), `:413-466` (prefix)
  - contract: `Mode::Diff` + `App.diff: Option<DiffView { pane, lines: Vec<String>, offset: usize, truncated: bool }>`; `Mode::Confirm(Pending)` with `enum Pending { Merge(PaneId), Discard(PaneId) }` (Copy). Prefix keys: `v` → Send(Diff) (enter Mode::Diff when `ServerMsg::Diff` arrives for the focused pane), `m` → Confirm(Merge), `X` → Confirm(Discard), and only on panes whose `branch` is Some (otherwise flash). In the diff view: j/k/PgUp/PgDn/g/G scroll, `m` confirms a merge, q/Esc leaves. Confirm: `y` sends, anything else cancels. If the pane is removed while one of these modes is open → Normal (same as the Scroll handling at :268-282).
  - done: `cargo test -p octo-tui app`

- [ ] 8. Draw stats, diff view and prompt
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:82-125` (sidebar), `:127-175` (draw_pane), `:175-230` (status/hints)
  - contract: sidebar line suffix `+I −D` (dim; only when `changes` is Some and non-zero; dropped if it doesn't fit). Diff mode draws `diff.lines` in the pane area (`+` green, `-` red, `@@` cyan, a `truncated` marker). The status line shows the confirmation prompt ("merge octo/x into main? y/n", "discard … (deletes uncommitted work)? y/n", plus "agent is working" when it is). Add hints for `v`/`m`/`X`.
  - done: `cargo test -p octo-tui view`

## Fresh session
- [ ] 9. Write `docs/decisions/0006-review-and-merge.md` from `git diff` + `PLAN.md`, add a "Status: amended by 0006" line to ADR 0005 (`--force` on discard), and update `docs/architecture.md` (crate table, Known limits).
  - done: the docs describe the behavior that shipped and any deviations from `PLAN.md`. Then run Verify from `CLAUDE.md`.
