//! Git worktrees for panes: each one gets its own checkout and branch, so
//! agents working on the same repository don't clash.

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use octo_protocol::DiffStat;
use tempfile::TempDir;

use crate::manifest::SavedWorktree;

/// Directory, relative to the repository's toplevel, that holds the worktrees.
const WORKTREE_DIR: &str = ".octo/worktrees";
const BRANCH_PREFIX: &str = "octo/";
const EXCLUDE_ENTRY: &str = ".octo/";

#[derive(Debug, Clone)]
pub(crate) struct Worktree {
    /// Toplevel of the repository the worktree was created from.
    pub repo: PathBuf,
    pub path: PathBuf,
    pub branch: String,
    /// Commit the branch started at.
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
fn current_branch(dir: &Path) -> Option<String> {
    git(dir, ["symbolic-ref", "--short", "-q", "HEAD"]).ok()
}

/// Counts what changed in the worktree since `base`, committed or not.
pub(crate) fn diff_stat(wt: &Worktree) -> Result<DiffStat, WorktreeError> {
    // `--no-optional-locks`: this runs periodically, so it must not take the
    // index lock from under the agent's own git commands.
    let numstat = git(
        &wt.path,
        ["--no-optional-locks", "diff", "--numstat", &wt.base, "--"],
    )?;
    let mut stat = DiffStat {
        files: 0,
        insertions: 0,
        deletions: 0,
    };
    for line in numstat.lines() {
        let mut fields = line.split('\t');
        // Binary files report `-`, which counts as no lines.
        let mut count = || fields.next().and_then(|f| f.parse().ok()).unwrap_or(0);
        stat.insertions = stat.insertions.saturating_add(count());
        stat.deletions = stat.deletions.saturating_add(count());
        stat.files = stat.files.saturating_add(1);
    }
    for _ in untracked(wt)?.lines() {
        stat.files = stat.files.saturating_add(1);
    }
    Ok(stat)
}

/// The patch against `base`, untracked files included, cut to at most `max`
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
    // The user's config must not change the prefixes or quote the paths.
    let mut command = git_command(&wt.path);
    command
        .args(["-c", "core.quotePath=false"])
        .args(["-c", "core.bigFileThreshold=4m"])
        .args(["--no-optional-locks", "diff", "--no-color", "--no-ext-diff"])
        .args(["--src-prefix=a/", "--dst-prefix=b/", &wt.base, "--"]);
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
    let range = format!("{}..refs/heads/{}", wt.base, wt.branch);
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
    if git(&wt.repo, ["rev-parse", "--verify", "--quiet", "MERGE_HEAD"]).is_ok() {
        return refuse(format!("{} has a merge in progress", wt.repo.display()));
    }
    if !is_clean(&wt.repo)? {
        return refuse(format!("{} has local changes", wt.repo.display()));
    }
    if current_branch(&wt.path).as_ref() != Some(&wt.branch) {
        return refuse(format!("the worktree is not on {}", wt.branch));
    }

    if !is_clean(&wt.path)? {
        git(&wt.path, ["add", "--all"])?;
        git(&wt.path, ["commit", "--quiet", "-m", message])?;
    }
    let reference = format!("refs/heads/{}", wt.branch);
    let tip = git(&wt.repo, ["rev-parse", "--verify", &reference])?;
    let range = format!("{}..{tip}", wt.base);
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
        if let Err(reset) = git(&wt.repo, ["reset", "--merge"]) {
            return refuse(format!(
                "{e}\n{} needs manual repair: {reset}",
                wt.repo.display()
            ));
        }
        return Err(e);
    }
    Ok(tip)
}

/// No staged, modified or untracked files, whatever the user's config hides.
fn is_clean(dir: &Path) -> Result<bool, WorktreeError> {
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
fn git<I, S>(dir: &Path, args: I) -> Result<String, WorktreeError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = git_command(dir);
    command.args(args);
    let stdout = output(command, &[])?;
    Ok(String::from_utf8_lossy(&stdout).trim().to_string())
}

fn git_command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir);
    command
}

/// Runs a git command, feeding it `input`, and returns its stdout.
fn output(mut command: Command, input: &[u8]) -> Result<Vec<u8>, WorktreeError> {
    let stdin = if input.is_empty() {
        Stdio::null()
    } else {
        Stdio::piped()
    };
    let mut child = command
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Git reads all of its input before it says much, so this can't deadlock.
    // A failed write means git gave up, and its own error says why.
    let written = child.stdin.take().map(|mut pipe| pipe.write_all(input));
    let output = child.wait_with_output()?;
    if output.status.success() {
        written.transpose()?;
        Ok(output.stdout)
    } else {
        // Some failures, merge conflicts among them, are reported on stdout.
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = match stderr.trim() {
            "" => String::from_utf8_lossy(&output.stdout).trim().to_string(),
            s => s.to_string(),
        };
        Err(WorktreeError::Git(message))
    }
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

        assert_eq!(
            diff_stat(&wt)?,
            DiffStat {
                files: 3,
                insertions: 2,
                deletions: 1
            }
        );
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

        assert!(err.to_string().contains("CONFLICT"), "{err}");
        assert_eq!(run(&wt.repo, &["status", "--porcelain"])?, "");
        assert_eq!(std::fs::read_to_string(wt.repo.join("a.txt"))?, "ours\n");
        assert_eq!(commit_count(&wt.repo)?, "2");
        assert!(wt.path.exists());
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
