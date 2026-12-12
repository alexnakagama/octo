# Tasks: Overlap warnings
Status: not started (build `workspace-folder` first; it edits the same files, so re-check the line numbers here before starting)

- [ ] 1. Add the wire type and bump the protocol (one mechanical change, so over 3 files)
  - edit: `crates/octo-protocol/src/{lib,messages}.rs`, plus `overlaps: Vec::new()` in each `PaneInfo` literal: `octo-protocol/src/messages.rs:614`, `octo-core/src/engine.rs:547`, `octo-server/src/notify.rs:192,260`, `octo-tui/src/status.rs:395`, `octo-tui/src/app.rs:3404,3432,4163,4770`, `octo-tui/src/view.rs:2786,2833,4331`, `octo/src/main.rs:782` (skip those ending in `..base`)
  - read: `crates/octo-protocol/src/messages.rs:119-128,260-289`
  - contract: `pub struct Overlap { pub pane: PaneId, pub files: Vec<String>, pub total: u32 }` (derives as `BaseStatus`); `PaneInfo.overlaps: Vec<Overlap>` after `base`; `PROTOCOL_VERSION = 15`
  - done: `cargo check --workspace --all-targets`
- [ ] 2. Return the changed paths from `diff_stat`
  - edit: `crates/octo-core/src/worktree.rs`, `crates/octo-core/src/engine.rs` (line 934 only) | read: `worktree.rs:218-244,287-300,597-627,761-789,1025-1070`
  - contract: `diff_stat(wt: &Worktree) -> Result<(DiffStat, BTreeSet<String>), WorktreeError>` — `--numstat -z`, `ls-files -z`; counts unchanged; remove `untracked` only if unused
  - test: committed, uncommitted, untracked, `año.txt`, and a rename giving both paths but `files == 1`
  - done: `cargo test -p octo-core worktree::tests`
- [ ] 3. Add the pure comparison
  - edit: `crates/octo-core/src/overlap.rs` (new), `crates/octo-core/src/lib.rs`
  - contract: `pub(crate) struct Work { pub pane: PaneId, pub repo: PathBuf, pub base_branch: String, pub files: Arc<BTreeSet<String>> }`; `pub(crate) fn find(work: &[Work], ignore: &[String]) -> HashMap<PaneId, Vec<Overlap>>` — peers by id, files sorted, cut at `MAX_FILES = 200`; `pub fn default_ignore() -> Vec<String>` (re-exported)
  - contract: an ignore entry without `/` matches a file name anywhere; with `/`, that path or anything below it
  - test: both directions, three peers, different repo, different base, ignored, the cap
  - done: `cargo test -p octo-core overlap::tests`
- [ ] 4. Publish overlaps from the measuring pass (after: 2, 3)
  - edit: `crates/octo-core/src/engine.rs`, `crates/octo-core/src/pane.rs` | read: `engine.rs:36-62,564-580,885-960,1685-1692,1787-1808`, `pane.rs:27-42`
  - contract: `PaneState.changed_files: Arc<BTreeSet<String>>`, set by `measure`, kept when git fails; `EngineConfig.overlap_ignore: Vec<String>`, default `overlap::default_ignore()`
  - contract: `fn refresh_overlaps(&self)`, called at the end of `refresh_changes`: gather `Work`, run `find` with no lock held, then write under the panes map and `pane.state` in `measure`'s order; skip removed peers; send `PaneUpdated` only if it differs
  - test: two worktree panes writing the same file each report the other once; closing one clears it; a merged PR is left out
  - done: `cargo test -p octo-core engine::tests::refresh_`

--- session cut: core -> config and UI ---

- [ ] 5. Add the `overlap_ignore` config key
  - edit: `crates/octo/src/{config,main}.rs`, `crates/octo-server/src/lib.rs`, and the 3 `ServerConfig` literals in `crates/octo-server/tests/attach.rs:24,614,832` | read: `config.rs:14-60,172-224,236-328`, `main.rs:483-491`, `octo-server/src/lib.rs:38-50,75-80`
  - contract: `Config.overlap_ignore: Option<Vec<String>>`; `ServerConfig.overlap_ignore: Vec<String>` — unset gives `default_ignore()`, `[]` ignores nothing, an empty entry is an error
  - done: `cargo test -p octo config::tests && cargo test -p octo-server --test attach`
- [ ] 6. Show the count in the sidebar (after: 1)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1090-1126,3161-3200`
  - contract: ` ⚠N` in `theme.warn`, N = distinct files over all peers; room goes to stats, then base, then overlap, then PR
  - done: `cargo test -p octo-tui view::tests::sidebar_shows`
- [ ] 7. Name the peer and files on the overview card (after: 1)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:2452-2537,3216-3245,3385-3392`
  - contract: last row of `inner` reads `⚠ codex: a.rs, b.rs +3` in `theme.warn`, `printable` and truncated; largest overlap first, other agents as `, +1 agent` — hidden while replying, if `inner.height < 4`, or if the peer isn't in `app.panes`
  - done: `cargo test -p octo-tui view::tests::overview_card`
- [ ] 8. Mark shared files in the diff's file panel (after: 1)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1438-1446,1535-1604,3767-3800`
  - contract: `draw_file_panel(.., shared: &HashSet<&str>, ..)` from the overlaps of `diff.pane`; a ` ⚠` tail in `theme.warn` before the comment mark, muted once viewed
  - done: `cargo test -p octo-tui view::tests::diff_panel`
- [ ] 9. Try it by hand in a throwaway repo, with two shell panes in worktrees editing one file (after: 4-8)
  - done: `cargo run -p octo -- --session overlap` shows all three marks, `cargo run -p octo -- --session overlap ls --json` lists `overlaps`; then run `kill-server` the same way and run Verify from `CLAUDE.md`

## Fresh session
- [ ] 10. Write `docs/decisions/0039-overlap-warnings.md` from `git diff` + `PLAN.md`; update `docs/agents.md` (after "Updating from the base branch", and the config block at 383), `docs/architecture.md:133-135` and README Features
  - done: records shipped behavior and deviations from `PLAN.md`
