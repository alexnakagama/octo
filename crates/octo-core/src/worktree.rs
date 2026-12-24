//! Git worktrees for panes: each one gets its own checkout and branch, so
//! agents working on the same repository don't clash.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use octo_protocol::DiffStat;
use octo_protocol::paths::WORKTREE_DIR;
use tempfile::TempDir;

use crate::command;
use crate::manifest::SavedWorktree;

const BRANCH_PREFIX: &str = "octo/";
const EXCLUDE_ENTRY: &str = ".octo/";
/// Generous, as a commit or checkout runs the user's hooks: it is there for a
/// git that would never finish.
const GIT_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone)]
pub(crate) struct Worktree {
    /// Toplevel of the repository the worktree was created from.
    pub repo: PathBuf,
    pub path: PathBuf,
    pub branch: String,
    /// Commit the branch started at. To compare against, use [`current_base`].
    pub base: String,
    /// Branch that was checked out in `repo` then; `None` on a detached HEAD.
    pub base_branch: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum WorktreeError {
    /// Git ran and failed; holds its stderr.
    #[error("{0}")]
    Git(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    /// A merge was not attempted, or was undone; holds the reason.
    #[error("{0}")]
    Refused(String),
    /// Merging left these files in conflict.
    #[error("conflicts in {}", .0.join(", "))]
    Conflict(Vec<String>),
}

/// Creates a worktree on a new branch at `HEAD` of the repository containing
/// `cwd`. `name` becomes the directory and branch name, with a numeric suffix
/// if either is taken.
pub(crate) fn create(cwd: &Path, name: &str) -> Result<Worktree, WorktreeError> {
    let repo = PathBuf::from(git(cwd, ["rev-parse", "--show-toplevel"])?);
    let base = git(&repo, ["rev-parse", "--verify", "HEAD"])?;
    let base_branch = current_branch(&repo);
    let (path, branch) = unused_slot(&repo, &slugify(name));
    // Before `worktree add`, so a failure here leaves nothing behind.
    exclude_octo_dir(&repo)?;
    git(
        &repo,
        [
            OsStr::new("worktree"),
            OsStr::new("add"),
            OsStr::new("-b"),
            OsStr::new(&branch),
            path.as_os_str(),
            OsStr::new(&base),
        ],
    )?;
    Ok(Worktree {
        repo,
        path,
        branch,
        base,
        base_branch,
    })
}

impl From<&Worktree> for SavedWorktree {
    fn from(wt: &Worktree) -> Self {
        SavedWorktree {
            repo: wt.repo.clone(),
            path: wt.path.clone(),
            branch: wt.branch.clone(),
            base: wt.base.clone(),
            base_branch: wt.base_branch.clone(),
        }
    }
}

/// Takes up a worktree saved by an earlier daemon. If its directory is gone,
/// checks the branch out there again; if the branch is gone too, that's an
/// error: nothing is ever recreated from scratch.
pub(crate) fn reattach(saved: &SavedWorktree) -> Result<Worktree, WorktreeError> {
    let wt = Worktree {
        repo: saved.repo.clone(),
        path: saved.path.clone(),
        branch: saved.branch.clone(),
        base: saved.base.clone(),
        base_branch: saved.base_branch.clone(),
    };
    let registered = list(&wt.repo)?.iter().any(|(path, _)| *path == wt.path);
    if wt.path.exists() {
        if registered {
            return Ok(wt);
        }
        return Err(WorktreeError::Refused(format!(
            "{} is no longer a worktree of {}",
            wt.path.display(),
            wt.repo.display()
        )));
    }
    let reference = format!("refs/heads/{}", wt.branch);
    if git(&wt.repo, ["rev-parse", "--verify", "--quiet", &reference]).is_err() {
        return Err(WorktreeError::Refused(format!(
            "branch {} no longer exists",
            wt.branch
        )));
    }
    if registered {
        // Git won't add over its record of the deleted directory.
        git(
            &wt.repo,
            [
                OsStr::new("worktree"),
                OsStr::new("remove"),
                wt.path.as_os_str(),
            ],
        )?;
    }
    git(
        &wt.repo,
        [
            OsStr::new("worktree"),
            OsStr::new("add"),
            wt.path.as_os_str(),
            OsStr::new(&wt.branch),
        ],
    )?;
    Ok(wt)
}

/// Worktrees octo made in `repo` whose path isn't in `known`. Where their
/// branches started wasn't recorded, so the base is where each one forked from
/// the branch checked out in `repo` now.
pub(crate) fn orphans(repo: &Path, known: &[PathBuf]) -> Result<Vec<Worktree>, WorktreeError> {
    let ours = repo.join(WORKTREE_DIR);
    let base_branch = current_branch(repo);
    let mut found = Vec::new();
    for (path, branch) in list(repo)? {
        if !path.starts_with(&ours) || !path.exists() || known.contains(&path) {
            continue;
        }
        let Some(branch) = branch else {
            continue; // Detached: there is no branch to merge or discard.
        };
        let reference = format!("refs/heads/{branch}");
        match git(repo, ["merge-base", &reference, "HEAD"]) {
            Ok(base) => found.push(Worktree {
                repo: repo.to_path_buf(),
                path,
                branch,
                base,
                base_branch: base_branch.clone(),
            }),
            Err(e) => tracing::warn!(path = %path.display(), "ignoring worktree: {e}"),
        }
    }
    Ok(found)
}

/// Every worktree of `repo` with the branch it has checked out, if any.
fn list(repo: &Path) -> Result<Vec<(PathBuf, Option<String>)>, WorktreeError> {
    let porcelain = git(repo, ["worktree", "list", "--porcelain"])?;
    let mut worktrees: Vec<(PathBuf, Option<String>)> = Vec::new();
    for line in porcelain.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            worktrees.push((PathBuf::from(path), None));
        } else if let Some(branch) = line.strip_prefix("branch refs/heads/")
            && let Some(last) = worktrees.last_mut()
        {
            last.1 = Some(branch.to_string());
        }
    }
    Ok(worktrees)
}

/// The branch checked out in `dir`, or `None` on a detached HEAD.
pub(crate) fn current_branch(dir: &Path) -> Option<String> {
    git(dir, ["symbolic-ref", "--short", "-q", "HEAD"]).ok()
}

/// The commit to compare `tip` against: where it last met the base branch, so
/// that what the base branch brought in doesn't count as the agent's work. Falls
/// back to `wt.base` if that can't be told, or if the base branch was rewritten.
pub(crate) fn current_base(wt: &Worktree, dir: &Path, tip: &str) -> String {
    let fork = || {
        let reference = format!("refs/heads/{}", wt.base_branch.as_ref()?);
        let fork = git(dir, ["merge-base", &reference, tip]).ok()?;
        is_ancestor(dir, &wt.base, &fork).then_some(fork)
    };
    fork().unwrap_or_else(|| wt.base.clone())
}

/// What the worktree's files are to be compared as. While the base branch is
/// being merged into it, that is the commit coming in: against `HEAD` the base
/// branch's own changes would show up as the agent's.
fn worktree_tip(wt: &Worktree) -> &'static str {
    let merging_base = wt.base_branch.as_ref().is_some_and(|branch| {
        let reference = format!("refs/heads/{branch}");
        is_ancestor(&wt.path, "MERGE_HEAD", &reference)
    });
    if merging_base { "MERGE_HEAD" } else { "HEAD" }
}

/// Also false if either commit doesn't exist.
pub(crate) fn is_ancestor(dir: &Path, ancestor: &str, descendant: &str) -> bool {
    git(dir, ["merge-base", "--is-ancestor", ancestor, descendant]).is_ok()
}

/// The commit the worktree's changes are counted from.
pub(crate) fn fork_point(wt: &Worktree) -> String {
    current_base(wt, &wt.path, worktree_tip(wt))
}

/// Counts what changed in the worktree since `fork`, its [`fork_point`],
/// committed or not, and returns the paths involved. A rename gives both its old
/// and new path.
pub(crate) fn diff_stat(
    wt: &Worktree,
    fork: &str,
) -> Result<(DiffStat, BTreeSet<String>), WorktreeError> {
    // `--no-optional-locks`: this runs periodically, so it must not take the
    // index lock from under the agent's own git commands.
    let numstat = nul_separated(
        &wt.path,
        ["--no-optional-locks", "diff", "--numstat", "-z", fork, "--"],
    )?;
    let mut stat = DiffStat {
        files: 0,
        insertions: 0,
        deletions: 0,
    };
    let mut paths = BTreeSet::new();
    let mut records = numstat.split_terminator('\0');
    while let Some(record) = records.next() {
        let mut fields = record.splitn(3, '\t');
        // Binary files report `-`, which counts as no lines.
        let mut count = || fields.next().and_then(|f| f.parse().ok()).unwrap_or(0);
        stat.insertions = stat.insertions.saturating_add(count());
        stat.deletions = stat.deletions.saturating_add(count());
        stat.files = stat.files.saturating_add(1);
        match fields.next() {
            // A rename: the old and new paths are records of their own.
            Some("") => paths.extend(records.by_ref().take(2).map(str::to_string)),
            Some(path) => {
                paths.insert(path.to_string());
            }
            None => {}
        }
    }
    let untracked = nul_separated(
        &wt.path,
        ["ls-files", "-z", "--others", "--exclude-standard"],
    )?;
    for path in untracked.split_terminator('\0') {
        stat.files = stat.files.saturating_add(1);
        paths.insert(path.to_string());
    }
    Ok((stat, paths))
}

/// Stdout of a git command run with `-z`. Not trimmed: a path can start with
/// blanks.
fn nul_separated<const N: usize>(dir: &Path, args: [&str; N]) -> Result<String, WorktreeError> {
    let mut command = git_command(dir);
    command.args(args);
    Ok(String::from_utf8_lossy(&output(command, &[])?).into_owned())
}

/// The patch against [`current_base`], untracked files included, cut to at most `max`
/// bytes. The flag says whether anything was cut. If the untracked files can't
/// be added to the patch, their names follow it instead.
pub(crate) fn diff(wt: &Worktree, max: usize) -> Result<(String, bool), WorktreeError> {
    let (index, unlisted) = match index_with_untracked(wt) {
        Ok(index) => (index, String::new()),
        Err(e) => {
            tracing::warn!(path = %wt.path.display(), "listing untracked files by name: {e}");
            (None, untracked(wt)?)
        }
    };
    let base = fork_point(wt);
    // The user's config must not change the prefixes or quote the paths.
    let mut command = git_command(&wt.path);
    command
        .args(["-c", "core.quotePath=false"])
        .args(["-c", "core.bigFileThreshold=4m"])
        .args(["--no-optional-locks", "diff", "--no-color", "--no-ext-diff"])
        .args(["--src-prefix=a/", "--dst-prefix=b/", &base, "--"]);
    if let Some(dir) = &index {
        command.env("GIT_INDEX_FILE", dir.path().join("index"));
    }
    // Not trimmed: trailing blanks are part of the patch.
    let mut text = String::from_utf8_lossy(&output(command, &[])?).into_owned();
    for path in unlisted.lines() {
        text.push_str("untracked: ");
        text.push_str(path);
        text.push('\n');
    }
    if text.len() <= max {
        return Ok((text, false));
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    Ok((text, true))
}

/// Untracked, non-ignored files, one per line.
fn untracked(wt: &Worktree) -> Result<String, WorktreeError> {
    git(&wt.path, ["ls-files", "--others", "--exclude-standard"])
}

/// A temporary directory with a copy of the worktree's index, named `index`,
/// in which the untracked files are marked as intended to be added, so that
/// `git diff` shows their contents. The real index isn't touched. `None` if
/// there are no untracked files.
fn index_with_untracked(wt: &Worktree) -> Result<Option<TempDir>, WorktreeError> {
    let mut list = git_command(&wt.path);
    list.args(["ls-files", "-z", "--others", "--exclude-standard"]);
    let names = output(list, &[])?;
    if names.is_empty() {
        return Ok(None);
    }
    let original = wt
        .path
        .join(git(&wt.path, ["rev-parse", "--git-path", "index"])?);
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join("index");
    // The copy keeps the original's time: git trusts a file's cached state only
    // if it is older than the index.
    let modified = std::fs::metadata(&original)?.modified()?;
    std::fs::copy(&original, &copy)?;
    std::fs::File::options()
        .write(true)
        .open(&copy)?
        .set_modified(modified)?;
    let mut add = git_command(&wt.path);
    add.args(["--literal-pathspecs", "add", "-N"])
        .args(["--pathspec-from-file=-", "--pathspec-file-nul"])
        .env("GIT_INDEX_FILE", &copy);
    output(add, &names)?;
    Ok(Some(dir))
}

/// What [`cleanup`] did with a worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cleanup {
    /// Directory and branch are gone.
    Removed,
    /// Directory is gone; the branch stays because it has new commits.
    RemovedKeptBranch,
    /// Nothing was touched, normally because of uncommitted changes.
    KeptDirty,
}

/// Removes the worktree and its branch, as far as nothing would be lost.
pub(crate) fn cleanup(wt: &Worktree) -> Cleanup {
    if !remove_if_clean(wt) {
        return Cleanup::KeptDirty;
    }
    // If git can't tell, keep the branch.
    let reference = format!("refs/heads/{}", wt.branch);
    let range = format!("{}..{reference}", current_base(wt, &wt.repo, &reference));
    if !matches!(git(&wt.repo, ["rev-list", "--count", &range]), Ok(n) if n == "0") {
        return Cleanup::RemovedKeptBranch;
    }
    match git(&wt.repo, ["branch", "-D", &wt.branch]) {
        Ok(_) => Cleanup::Removed,
        Err(e) => {
            tracing::warn!(branch = %wt.branch, "keeping branch: {e}");
            Cleanup::RemovedKeptBranch
        }
    }
}

/// Removes the worktree directory unless that would lose uncommitted work.
fn remove_if_clean(wt: &Worktree) -> bool {
    // Never `--force`: git refuses to remove modified or untracked files. A
    // user config that hides untracked files would defeat that check.
    let remove = [
        OsStr::new("-c"),
        OsStr::new("status.showUntrackedFiles=normal"),
        OsStr::new("worktree"),
        OsStr::new("remove"),
        wt.path.as_os_str(),
    ];
    match git(&wt.repo, remove) {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(path = %wt.path.display(), "keeping worktree: {e}");
            false
        }
    }
}

/// Commits whatever is uncommitted in the worktree, then squashes its branch
/// into the base branch as one commit in the main checkout. Returns the branch
/// commit that was merged, for [`cleanup_merged`].
///
/// On any error the main checkout is left as it was.
pub(crate) fn squash_merge(wt: &Worktree, message: &str) -> Result<String, WorktreeError> {
    let refuse = |reason: String| Err(WorktreeError::Refused(reason));
    let Some(base_branch) = &wt.base_branch else {
        return refuse("the worktree started on a detached HEAD".to_string());
    };
    if current_branch(&wt.repo).as_ref() != Some(base_branch) {
        return refuse(format!("{} is not on {base_branch}", wt.repo.display()));
    }
    // A merge with nothing left to commit looks clean, but `reset --merge`
    // below would abort it.
    if is_merging(&wt.repo) {
        return refuse(format!("{} has a merge in progress", wt.repo.display()));
    }
    if !is_clean(&wt.repo)? {
        return refuse(format!("{} has local changes", wt.repo.display()));
    }
    if current_branch(&wt.path).as_ref() != Some(&wt.branch) {
        return refuse(format!("the worktree is not on {}", wt.branch));
    }

    // Before `add --all`, which would take the conflict markers as resolved.
    refuse_unmerged(&wt.path)?;

    // A resolved merge needs its commit even if it changed no file.
    if !is_clean(&wt.path)? || is_merging(&wt.path) {
        commit_all(&wt.path, message)?;
    }
    let reference = format!("refs/heads/{}", wt.branch);
    let tip = git(&wt.repo, ["rev-parse", "--verify", &reference])?;
    let range = format!("{}..{tip}", current_base(wt, &wt.repo, &tip));
    if git(&wt.repo, ["rev-list", "--count", &range])? == "0" {
        return refuse("nothing to merge".to_string());
    }

    let merged = git(&wt.repo, ["-c", "merge.ff=true", "merge", "--squash", &tip]).and_then(|_| {
        // The branch's commits may add up to nothing the base doesn't have.
        if git(&wt.repo, ["diff", "--cached", "--quiet"]).is_ok() {
            return Err(WorktreeError::Refused("nothing to merge".to_string()));
        }
        git(&wt.repo, ["commit", "--quiet", "-m", message])
    });
    if let Err(e) = merged {
        // Read before the reset, which forgets them.
        let files = unmerged(&wt.repo).unwrap_or_default();
        if let Err(reset) = git(&wt.repo, ["reset", "--merge"]) {
            return refuse(format!(
                "{e}\n{} needs manual repair: {reset}",
                wt.repo.display()
            ));
        }
        return Err(if files.is_empty() {
            e
        } else {
            WorktreeError::Conflict(files)
        });
    }
    Ok(tip)
}

/// How many commits of the base branch the worktree doesn't have yet; 0 if it
/// has no base branch.
pub(crate) fn behind(wt: &Worktree) -> Result<u32, WorktreeError> {
    let Some(base_branch) = &wt.base_branch else {
        return Ok(0);
    };
    let range = format!("HEAD..refs/heads/{base_branch}");
    let count = git(&wt.path, ["rev-list", "--count", &range])?;
    count
        .parse()
        .map_err(|_| WorktreeError::Git(format!("not a commit count: {count}")))
}

/// Merges the base branch into the worktree, committing what is uncommitted
/// first. Returns how many commits came in; with 0, nothing was touched.
///
/// A conflict stays in the worktree to be resolved there. Any other failed
/// merge is undone. The main checkout is never touched.
pub(crate) fn update(wt: &Worktree, message: &str) -> Result<u32, WorktreeError> {
    let refuse = |reason: String| Err(WorktreeError::Refused(reason));
    let Some(base_branch) = &wt.base_branch else {
        return refuse("the worktree started on a detached HEAD".to_string());
    };
    if current_branch(&wt.path).as_ref() != Some(&wt.branch) {
        return refuse(format!("the worktree is not on {}", wt.branch));
    }
    if is_merging(&wt.path) {
        return refuse("the worktree has a merge in progress".to_string());
    }
    // A stash that didn't apply leaves conflicts without a merge.
    refuse_unmerged(&wt.path)?;
    let commits = behind(wt)?;
    if commits == 0 {
        return Ok(0);
    }

    if !is_clean(&wt.path)? {
        commit_all(&wt.path, message)?;
    }
    let reference = format!("refs/heads/{base_branch}");
    let merge = [
        "-c",
        "merge.ff=true",
        "merge",
        "--quiet",
        "--no-edit",
        &reference,
    ];
    if let Err(e) = git(&wt.path, merge) {
        let files = unmerged(&wt.path).unwrap_or_default();
        if !files.is_empty() {
            return Err(WorktreeError::Conflict(files));
        }
        if is_merging(&wt.path)
            && let Err(abort) = git(&wt.path, ["merge", "--abort"])
        {
            return refuse(format!(
                "{e}\n{} needs manual repair: {abort}",
                wt.path.display()
            ));
        }
        return Err(e);
    }
    Ok(commits)
}

/// The files with unresolved conflicts in `dir`. Git quotes a name that has
/// control characters.
pub(crate) fn unmerged(dir: &Path) -> Result<Vec<String>, WorktreeError> {
    let names = git(
        dir,
        [
            "-c",
            "core.quotePath=false",
            "--no-optional-locks",
            "diff",
            "--name-only",
            "--diff-filter=U",
        ],
    )?;
    Ok(names.lines().map(str::to_string).collect())
}

pub(crate) fn refuse_unmerged(dir: &Path) -> Result<(), WorktreeError> {
    let files = unmerged(dir)?;
    if files.is_empty() {
        return Ok(());
    }
    Err(WorktreeError::Refused(format!(
        "the worktree has unresolved conflicts in {}",
        files.join(", ")
    )))
}

pub(crate) fn is_merging(dir: &Path) -> bool {
    git(dir, ["rev-parse", "--verify", "--quiet", "MERGE_HEAD"]).is_ok()
}

pub(crate) fn commit_all(dir: &Path, message: &str) -> Result<(), WorktreeError> {
    git(dir, ["add", "--all"])?;
    git(dir, ["commit", "--quiet", "-m", message])?;
    Ok(())
}

/// No staged, modified or untracked files, whatever the user's config hides.
pub(crate) fn is_clean(dir: &Path) -> Result<bool, WorktreeError> {
    Ok(git(dir, ["status", "--porcelain", "--untracked-files=normal"])?.is_empty())
}

/// Removes a worktree whose branch was squash-merged at commit `merged`. Keeps
/// anything the agent added since.
pub(crate) fn cleanup_merged(wt: &Worktree, merged: &str) -> Cleanup {
    if !remove_if_clean(wt) {
        return Cleanup::KeptDirty;
    }
    // Deletes the branch only if it still points at `merged`.
    let reference = format!("refs/heads/{}", wt.branch);
    match git(&wt.repo, ["update-ref", "-d", &reference, merged]) {
        Ok(_) => Cleanup::Removed,
        Err(e) => {
            tracing::warn!(branch = %wt.branch, "keeping branch: {e}");
            Cleanup::RemovedKeptBranch
        }
    }
}

/// Deletes the worktree and its branch, **including any work in them**. Only
/// for when the user has explicitly asked for that.
pub(crate) fn discard(wt: &Worktree) -> Result<(), WorktreeError> {
    git(
        &wt.repo,
        [
            OsStr::new("worktree"),
            OsStr::new("remove"),
            OsStr::new("--force"),
            wt.path.as_os_str(),
        ],
    )?;
    git(&wt.repo, ["branch", "-D", &wt.branch])?;
    Ok(())
}

/// Runs git in `dir` and returns its trimmed stdout.
pub(crate) fn git<I, S>(dir: &Path, args: I) -> Result<String, WorktreeError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = git_command(dir);
    command.args(args);
    let stdout = output(command, &[])?;
    Ok(String::from_utf8_lossy(&stdout).trim().to_string())
}

pub(crate) fn git_command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir);
    command
}

/// Runs a git command, feeding it `input`, and returns its stdout.
fn output(command: Command, input: &[u8]) -> Result<Vec<u8>, WorktreeError> {
    let Some(done) = command::run(command, input, GIT_TIMEOUT)? else {
        return Err(timed_out("git", GIT_TIMEOUT));
    };
    if done.status.success() {
        return Ok(done.stdout);
    }
    // Some failures, merge conflicts among them, are reported on stdout.
    let stderr = String::from_utf8_lossy(&done.stderr);
    let message = match stderr.trim() {
        "" => String::from_utf8_lossy(&done.stdout).trim().to_string(),
        s => s.to_string(),
    };
    Err(WorktreeError::Git(message))
}

pub(crate) fn timed_out(program: &str, timeout: Duration) -> WorktreeError {
    WorktreeError::Refused(format!(
        "`{program}` timed out after {}s",
        timeout.as_secs()
    ))
}

/// Reduces a pane name to something valid as both a directory and a branch.
fn slugify(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    match slug.trim_matches('-') {
        "" => "agent".to_string(),
        s => s.to_string(),
    }
}

/// The first of `slug`, `slug-2`, `slug-3`, … with neither path nor branch.
fn unused_slot(repo: &Path, slug: &str) -> (PathBuf, String) {
    let mut n = 1u32;
    loop {
        let candidate = if n == 1 {
            slug.to_string()
        } else {
            format!("{slug}-{n}")
        };
        let path = repo.join(WORKTREE_DIR).join(&candidate);
        let branch = format!("{BRANCH_PREFIX}{candidate}");
        let reference = format!("refs/heads/{branch}");
        let branch_exists = git(repo, ["rev-parse", "--verify", "--quiet", &reference]).is_ok();
        if !path.exists() && !branch_exists {
            return (path, branch);
        }
        n += 1;
    }
}

/// Keeps `.octo/` out of `git status` without touching tracked files.
fn exclude_octo_dir(repo: &Path) -> Result<(), WorktreeError> {
    let common = repo.join(git(repo, ["rev-parse", "--git-common-dir"])?);
    let info = common.join("info");
    let file = info.join("exclude");
    let current = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    if String::from_utf8_lossy(&current)
        .lines()
        .any(|line| line.trim() == EXCLUDE_ENTRY)
    {
        return Ok(());
    }
    std::fs::create_dir_all(&info)?;
    let separator = if current.is_empty() || current.ends_with(b"\n") {
        ""
    } else {
        "\n"
    };
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)?;
    writeln!(out, "{separator}{EXCLUDE_ENTRY}")?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// Runs git with an identity, so it works without any git config.
    pub(crate) fn run(dir: &Path, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
        let mut full = vec![
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
        ];
        full.extend_from_slice(args);
        Ok(git(dir, full)?)
    }

    /// A temporary repository with one commit.
    pub(crate) fn repo() -> Result<TempDir, Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        run(dir.path(), &["init", "--quiet"])?;
        // For the commits made by the code under test.
        run(dir.path(), &["config", "user.name", "test"])?;
        run(dir.path(), &["config", "user.email", "test@example.com"])?;
        run(dir.path(), &["config", "commit.gpgsign", "false"])?;
        run(
            dir.path(),
            &["commit", "--quiet", "--allow-empty", "-m", "init"],
        )?;
        Ok(dir)
    }

    #[test]
    fn create_adds_a_branch_at_head_in_an_ignored_directory() -> TestResult {
        let dir = repo()?;
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub)?;

        let wt = create(&sub, "claude")?;

        assert_eq!(wt.repo, dir.path().canonicalize()?);
        assert_eq!(wt.path, wt.repo.join(".octo/worktrees/claude"));
        assert_eq!(wt.branch, "octo/claude");
        assert_eq!(wt.base, run(&wt.repo, &["rev-parse", "HEAD"])?);
        assert_eq!(
            wt.base_branch,
            Some(run(&wt.repo, &["branch", "--show-current"])?)
        );
        assert_eq!(run(&wt.path, &["branch", "--show-current"])?, "octo/claude");
        assert_eq!(run(&wt.repo, &["status", "--porcelain"])?, "");
        Ok(())
    }

    #[test]
    fn create_records_no_base_branch_on_a_detached_head() -> TestResult {
        let dir = repo()?;
        run(dir.path(), &["checkout", "--quiet", "--detach"])?;
        assert_eq!(create(dir.path(), "claude")?.base_branch, None);
        Ok(())
    }

    /// A worktree with a committed change, an uncommitted one and a new file.
    fn changed_worktree(repo: &Path) -> Result<Worktree, Box<dyn std::error::Error>> {
        std::fs::write(repo.join("a.txt"), "one\ntwo\n")?;
        run(repo, &["add", "a.txt"])?;
        run(repo, &["commit", "--quiet", "-m", "add a"])?;
        let wt = create(repo, "claude")?;
        std::fs::write(wt.path.join("bin"), [0u8, 1, 2])?;
        run(&wt.path, &["add", "bin"])?;
        run(&wt.path, &["commit", "--quiet", "-m", "binary"])?;
        std::fs::write(wt.path.join("a.txt"), "one\nTWO\nthree\n")?;
        std::fs::write(wt.path.join("new.txt"), "hello\n")?;
        Ok(wt)
    }

    #[test]
    fn diff_stat_counts_committed_uncommitted_and_untracked_changes() -> TestResult {
        let dir = repo()?;
        let wt = changed_worktree(dir.path())?;

        let (stat, paths) = diff_stat(&wt, &fork_point(&wt))?;
        assert_eq!(
            stat,
            DiffStat {
                files: 3,
                insertions: 2,
                deletions: 1
            }
        );
        assert!(paths.iter().eq(["a.txt", "bin", "new.txt"]), "{paths:?}");
        Ok(())
    }

    #[test]
    fn diff_stat_gives_both_paths_of_a_rename_and_names_unquoted() -> TestResult {
        let dir = repo()?;
        commit_file(dir.path(), "old.txt", "one\ntwo\n")?;
        let wt = create(dir.path(), "claude")?;
        run(&wt.path, &["mv", "old.txt", "new.txt"])?;

        let (stat, paths) = diff_stat(&wt, &fork_point(&wt))?;
        assert_eq!(stat.files, 1);
        assert!(paths.iter().eq(["new.txt", "old.txt"]), "{paths:?}");

        std::fs::write(wt.path.join("año.txt"), "hola\n")?;
        let (stat, paths) = diff_stat(&wt, &fork_point(&wt))?;
        assert_eq!(stat.files, 2);
        assert!(paths.contains("año.txt"), "{paths:?}");
        Ok(())
    }

    #[test]
    fn diff_shows_untracked_contents_and_can_be_cut() -> TestResult {
        let dir = repo()?;
        let wt = changed_worktree(dir.path())?;

        let (text, truncated) = diff(&wt, 1 << 20)?;
        assert!(!truncated);
        assert!(text.contains("+three"));
        assert!(text.contains("+++ b/new.txt\n@@ -0,0 +1 @@\n+hello\n"));
        assert!(!text.contains("untracked: "));

        std::fs::write(wt.path.join("a.txt"), "é".repeat(100))?;
        let full = diff(&wt, 1 << 20)?.0;
        let inside_a_char = full.find('é').ok_or("no é")? + 1;
        let (cut, truncated) = diff(&wt, inside_a_char)?;
        assert!(truncated);
        assert_eq!(cut, full[..inside_a_char - 1]);
        Ok(())
    }

    #[test]
    fn diff_shows_odd_names_as_they_are_whatever_the_config_says() -> TestResult {
        let dir = repo()?;
        run(dir.path(), &["config", "diff.noprefix", "true"])?;
        let wt = create(dir.path(), "claude")?;
        std::fs::write(wt.path.join("año nuevo *.txt"), "hola\n")?;

        let (text, _) = diff(&wt, 1 << 20)?;

        assert!(
            text.starts_with("diff --git a/año nuevo *.txt b/año nuevo *.txt\n"),
            "{text}"
        );
        assert!(text.contains("\n+hola\n"), "{text}");
        Ok(())
    }

    #[test]
    fn diff_leaves_the_index_alone() -> TestResult {
        let dir = repo()?;
        let wt = changed_worktree(dir.path())?;
        let before = run(&wt.path, &["status", "--short"])?;

        diff(&wt, 1 << 20)?;

        assert_eq!(run(&wt.path, &["status", "--short"])?, before);
        assert!(before.contains("?? new.txt"));
        Ok(())
    }

    #[test]
    fn create_picks_a_free_slug_and_excludes_only_once() -> TestResult {
        let dir = repo()?;
        run(dir.path(), &["branch", "octo/claude-2"])?;

        let first = create(dir.path(), "claude")?;
        let second = create(dir.path(), "claude")?;

        assert_eq!(first.branch, "octo/claude");
        assert_eq!(second.branch, "octo/claude-3");
        let exclude = std::fs::read_to_string(dir.path().join(".git/info/exclude"))?;
        assert_eq!(exclude.lines().filter(|l| *l == ".octo/").count(), 1);
        Ok(())
    }

    #[test]
    fn create_turns_any_name_into_a_valid_slug() -> TestResult {
        let dir = repo()?;
        assert_eq!(
            create(dir.path(), "../my agent.lock")?.branch,
            "octo/my-agent-lock"
        );
        assert_eq!(create(dir.path(), "//")?.branch, "octo/agent");
        Ok(())
    }

    #[test]
    fn create_fails_outside_a_repository_or_without_commits() -> TestResult {
        let plain = tempfile::tempdir()?;
        let err = create(plain.path(), "claude").err().ok_or("no error")?;
        assert!(matches!(err, WorktreeError::Git(ref m) if m.contains("not a git repository")));

        run(plain.path(), &["init", "--quiet"])?;
        let err = create(plain.path(), "claude").err().ok_or("no error")?;
        assert!(matches!(err, WorktreeError::Git(ref m) if !m.is_empty()));
        Ok(())
    }

    fn branches(repo: &Path) -> Result<String, Box<dyn std::error::Error>> {
        run(repo, &["branch", "--list", "octo/*"])
    }

    #[test]
    fn cleanup_removes_an_untouched_worktree_and_its_branch() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;

        assert_eq!(cleanup(&wt), Cleanup::Removed);

        assert!(!wt.path.exists());
        assert_eq!(branches(&wt.repo)?, "");
        Ok(())
    }

    #[test]
    fn cleanup_keeps_a_worktree_with_an_untracked_file() -> TestResult {
        let dir = repo()?;
        run(dir.path(), &["config", "status.showUntrackedFiles", "no"])?;
        let wt = create(dir.path(), "claude")?;
        std::fs::write(wt.path.join("notes.txt"), "work")?;

        assert_eq!(cleanup(&wt), Cleanup::KeptDirty);

        assert!(wt.path.join("notes.txt").exists());
        assert!(branches(&wt.repo)?.contains("octo/claude"));
        Ok(())
    }

    #[test]
    fn cleanup_keeps_a_branch_with_new_commits() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        run(
            &wt.path,
            &["commit", "--quiet", "--allow-empty", "-m", "work"],
        )?;

        assert_eq!(cleanup(&wt), Cleanup::RemovedKeptBranch);

        assert!(!wt.path.exists());
        assert!(branches(&wt.repo)?.contains("octo/claude"));
        Ok(())
    }

    fn commit_file(dir: &Path, name: &str, content: &str) -> TestResult {
        std::fs::write(dir.join(name), content)?;
        run(dir, &["add", name])?;
        run(dir, &["commit", "--quiet", "-m", name])?;
        Ok(())
    }

    fn commit_count(repo: &Path) -> Result<String, Box<dyn std::error::Error>> {
        run(repo, &["rev-list", "--count", "HEAD"])
    }

    #[test]
    fn squash_merge_lands_all_work_as_one_commit() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        commit_file(&wt.path, "a.txt", "a")?;
        commit_file(&wt.path, "b.txt", "b")?;
        std::fs::write(wt.path.join("c.txt"), "uncommitted")?;

        let tip = squash_merge(&wt, "claude (octo/claude)")?;

        assert_eq!(commit_count(&wt.repo)?, "2");
        assert_eq!(
            run(&wt.repo, &["log", "-1", "--format=%s"])?,
            "claude (octo/claude)"
        );
        for file in ["a.txt", "b.txt", "c.txt"] {
            assert!(wt.repo.join(file).exists(), "{file}");
        }
        assert_eq!(cleanup_merged(&wt, &tip), Cleanup::Removed);
        assert!(!wt.path.exists());
        assert_eq!(branches(&wt.repo)?, "");
        Ok(())
    }

    #[test]
    fn cleanup_merged_keeps_a_commit_made_after_the_merge() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        commit_file(&wt.path, "a.txt", "a")?;
        let tip = squash_merge(&wt, "merge")?;
        commit_file(&wt.path, "late.txt", "late")?;

        assert_eq!(cleanup_merged(&wt, &tip), Cleanup::RemovedKeptBranch);

        assert!(branches(&wt.repo)?.contains("octo/claude"));
        Ok(())
    }

    #[test]
    fn squash_merge_refuses_without_touching_anything() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        let refusal = |wt: &Worktree| match squash_merge(wt, "merge") {
            Err(WorktreeError::Refused(reason)) => Ok(reason),
            other => Err(format!("not refused: {other:?}")),
        };

        assert_eq!(refusal(&wt)?, "nothing to merge");

        std::fs::write(wt.path.join("work.txt"), "work")?;
        std::fs::write(wt.repo.join("local.txt"), "mine")?;
        assert!(refusal(&wt)?.ends_with("has local changes"));
        std::fs::remove_file(wt.repo.join("local.txt"))?;

        run(&wt.repo, &["checkout", "--quiet", "-b", "other"])?;
        assert!(refusal(&wt)?.contains("is not on"));

        let detached = Worktree {
            base_branch: None,
            ..wt.clone()
        };
        assert!(refusal(&detached)?.contains("detached HEAD"));

        // The agent's work was never committed.
        assert_eq!(run(&wt.path, &["status", "--porcelain"])?, "?? work.txt");
        assert_eq!(commit_count(&wt.repo)?, "1");
        Ok(())
    }

    #[test]
    fn squash_merge_conflict_leaves_the_main_checkout_clean() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        commit_file(&wt.path, "a.txt", "theirs\n")?;
        commit_file(dir.path(), "a.txt", "ours\n")?;

        let err = squash_merge(&wt, "merge").err().ok_or("merged")?;

        assert!(
            matches!(err, WorktreeError::Conflict(ref files) if files == &["a.txt"]),
            "{err:?}"
        );
        assert_eq!(run(&wt.repo, &["status", "--porcelain"])?, "");
        assert_eq!(std::fs::read_to_string(wt.repo.join("a.txt"))?, "ours\n");
        assert_eq!(commit_count(&wt.repo)?, "2");
        assert!(wt.path.exists());
        Ok(())
    }

    #[test]
    fn stat_and_diff_leave_out_what_was_merged_from_the_base() -> TestResult {
        let dir = repo()?;
        commit_file(dir.path(), "a.txt", "one\n")?;
        let wt = create(dir.path(), "claude")?;
        commit_file(&wt.path, "a.txt", "agent\n")?;
        commit_file(dir.path(), "base.txt", "base\n")?;
        let base_branch = wt.base_branch.clone().ok_or("detached")?;
        let one_line = DiffStat {
            files: 1,
            insertions: 1,
            deletions: 1,
        };

        run(&wt.path, &["merge", "--quiet", "--no-edit", &base_branch])?;

        assert_eq!(diff_stat(&wt, &fork_point(&wt))?.0, one_line);
        let (text, _) = diff(&wt, 1 << 20)?;
        assert!(
            text.contains("+agent") && !text.contains("base.txt"),
            "{text}"
        );

        commit_file(dir.path(), "a.txt", "ours\n")?;
        commit_file(dir.path(), "more.txt", "more\n")?;
        assert_eq!(diff_stat(&wt, &fork_point(&wt))?.0, one_line);
        assert!(run(&wt.path, &["merge", "--no-edit", &base_branch]).is_err());

        // Mid-conflict: only what differs from the incoming base is the agent's.
        let (text, _) = diff(&wt, 1 << 20)?;
        assert!(text.contains("+agent"), "{text}");
        assert!(!text.contains("more.txt"), "{text}");
        assert_eq!(diff_stat(&wt, &fork_point(&wt))?.0.files, 1);
        Ok(())
    }

    #[test]
    fn a_rewritten_base_branch_leaves_the_recorded_base() -> TestResult {
        let dir = repo()?;
        commit_file(dir.path(), "a.txt", "a")?;
        let wt = create(dir.path(), "claude")?;
        run(&wt.repo, &["reset", "--quiet", "--hard", "HEAD~"])?;

        assert_eq!(current_base(&wt, &wt.path, "HEAD"), wt.base);
        assert_eq!(diff_stat(&wt, &fork_point(&wt))?.0.files, 0);
        assert_eq!(cleanup(&wt), Cleanup::Removed);
        Ok(())
    }

    #[test]
    fn cleanup_removes_a_branch_that_only_caught_up_with_the_base() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        commit_file(dir.path(), "a.txt", "a")?;
        let base_branch = wt.base_branch.clone().ok_or("detached")?;
        run(&wt.path, &["merge", "--quiet", &base_branch])?;

        let err = squash_merge(&wt, "merge").err().ok_or("merged")?;
        assert_eq!(err.to_string(), "nothing to merge");
        assert_eq!(cleanup(&wt), Cleanup::Removed);
        Ok(())
    }

    #[test]
    fn update_merges_the_base_and_leaves_the_main_checkout_alone() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        assert_eq!(update(&wt, "wip")?, 0);
        std::fs::write(wt.path.join("work.txt"), "work")?;
        assert_eq!(update(&wt, "wip")?, 0);
        assert_eq!(run(&wt.path, &["status", "--porcelain"])?, "?? work.txt");

        commit_file(dir.path(), "a.txt", "a")?;
        commit_file(dir.path(), "b.txt", "b")?;
        let head = run(&wt.repo, &["rev-parse", "HEAD"])?;
        assert_eq!(behind(&wt)?, 2);

        assert_eq!(update(&wt, "wip")?, 2);

        assert_eq!(behind(&wt)?, 0);
        for file in ["a.txt", "b.txt", "work.txt"] {
            assert!(wt.path.join(file).exists(), "{file}");
        }
        assert_eq!(run(&wt.path, &["status", "--porcelain"])?, "");
        assert_eq!(run(&wt.repo, &["rev-parse", "HEAD"])?, head);
        assert_eq!(run(&wt.repo, &["status", "--porcelain"])?, "");
        Ok(())
    }

    #[test]
    fn update_keeps_a_conflict_until_it_is_resolved_then_merges() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        std::fs::write(wt.path.join("año.txt"), "theirs\n")?;
        commit_file(dir.path(), "año.txt", "ours\n")?;
        let head = run(&wt.repo, &["rev-parse", "HEAD"])?;

        let err = update(&wt, "wip").err().ok_or("updated")?;

        assert!(
            matches!(err, WorktreeError::Conflict(ref files) if files == &["año.txt"]),
            "{err:?}"
        );
        assert!(std::fs::read_to_string(wt.path.join("año.txt"))?.contains("<<<<<<<"));
        for refused in [
            update(&wt, "wip").map(drop),
            squash_merge(&wt, "merge").map(drop),
        ] {
            assert!(
                matches!(refused, Err(WorktreeError::Refused(_))),
                "{refused:?}"
            );
        }
        assert_eq!(unmerged(&wt.path)?, ["año.txt"]);
        assert_eq!(run(&wt.repo, &["rev-parse", "HEAD"])?, head);
        assert_eq!(run(&wt.repo, &["status", "--porcelain"])?, "");

        // Resolved in favour of the branch's side, then left for `m` to commit.
        std::fs::write(wt.path.join("año.txt"), "ours\n")?;
        run(&wt.path, &["add", "año.txt"])?;
        std::fs::write(wt.path.join("more.txt"), "more")?;
        squash_merge(&wt, "merge")?;

        assert!(!is_merging(&wt.path));
        assert!(wt.repo.join("more.txt").exists());
        Ok(())
    }

    #[test]
    fn squash_merge_commits_a_resolved_merge_that_changed_nothing() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        commit_file(&wt.path, "a.txt", "theirs\n")?;
        commit_file(&wt.path, "b.txt", "b")?;
        commit_file(dir.path(), "a.txt", "ours\n")?;
        assert!(update(&wt, "wip").is_err());
        run(&wt.path, &["checkout", "--quiet", "--ours", "a.txt"])?;
        run(&wt.path, &["add", "a.txt"])?;
        assert_eq!(run(&wt.path, &["status", "--porcelain"])?, "");

        squash_merge(&wt, "merge")?;

        assert!(!is_merging(&wt.path));
        assert!(wt.repo.join("b.txt").exists());
        Ok(())
    }

    #[test]
    fn update_refuses_on_a_detached_base_or_another_branch() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        let detached = Worktree {
            base_branch: None,
            ..wt.clone()
        };
        assert_eq!(behind(&detached)?, 0);
        assert!(matches!(
            update(&detached, "wip"),
            Err(WorktreeError::Refused(_))
        ));

        run(&wt.path, &["checkout", "--quiet", "-b", "elsewhere"])?;
        assert!(matches!(update(&wt, "wip"), Err(WorktreeError::Refused(_))));
        Ok(())
    }

    #[test]
    fn reattach_reuses_an_existing_worktree_with_its_changes() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        std::fs::write(wt.path.join("notes.txt"), "work")?;

        let again = reattach(&SavedWorktree::from(&wt))?;

        assert_eq!(again.path, wt.path);
        assert_eq!(again.base, wt.base);
        assert!(again.path.join("notes.txt").exists());
        Ok(())
    }

    #[test]
    fn reattach_checks_the_branch_out_again_if_the_directory_is_gone() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        commit_file(&wt.path, "a.txt", "a")?;
        std::fs::remove_dir_all(&wt.path)?;

        reattach(&SavedWorktree::from(&wt))?;

        assert_eq!(run(&wt.path, &["branch", "--show-current"])?, wt.branch);
        assert!(wt.path.join("a.txt").exists());
        Ok(())
    }

    #[test]
    fn reattach_fails_if_the_branch_is_gone() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        discard(&wt)?;

        let err = reattach(&SavedWorktree::from(&wt))
            .err()
            .ok_or("reattached")?;

        assert!(err.to_string().contains("no longer exists"), "{err}");
        assert!(!wt.path.exists());
        Ok(())
    }

    #[test]
    fn orphans_are_octo_worktrees_nobody_knows_about() -> TestResult {
        let dir = repo()?;
        let known = create(dir.path(), "known")?;
        let lost = create(dir.path(), "lost")?;
        commit_file(&lost.path, "a.txt", "a")?;
        commit_file(dir.path(), "b.txt", "b")?;
        let elsewhere = lost.repo.join("elsewhere");
        let elsewhere = elsewhere.to_str().ok_or("path")?;
        run(&lost.repo, &["worktree", "add", "--quiet", elsewhere])?;

        let found = orphans(&lost.repo, std::slice::from_ref(&known.path))?;

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, lost.path);
        assert_eq!(found[0].branch, "octo/lost");
        assert_eq!(found[0].base, lost.base);
        assert_eq!(found[0].base_branch, lost.base_branch);
        Ok(())
    }

    #[test]
    fn discard_removes_a_dirty_worktree_and_its_branch() -> TestResult {
        let dir = repo()?;
        let wt = create(dir.path(), "claude")?;
        commit_file(&wt.path, "a.txt", "a")?;
        std::fs::write(wt.path.join("notes.txt"), "work")?;

        discard(&wt)?;

        assert!(!wt.path.exists());
        assert_eq!(branches(&wt.repo)?, "");
        Ok(())
    }
}
