//! Git worktrees for panes: each one gets its own checkout and branch, so
//! agents working on the same repository don't clash.

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum WorktreeError {
    /// Git ran and failed; holds its stderr.
    #[error("{0}")]
    Git(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// Creates a worktree on a new branch at `HEAD` of the repository containing
/// `cwd`. `name` becomes the directory and branch name, with a numeric suffix
/// if either is taken.
pub(crate) fn create(cwd: &Path, name: &str) -> Result<Worktree, WorktreeError> {
    let repo = PathBuf::from(git(cwd, ["rev-parse", "--show-toplevel"])?);
    let base = git(&repo, ["rev-parse", "--verify", "HEAD"])?;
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
    })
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
    // Never `--force`: git refuses to remove modified or untracked files. A
    // user config that hides untracked files would defeat that check.
    let remove = [
        OsStr::new("-c"),
        OsStr::new("status.showUntrackedFiles=normal"),
        OsStr::new("worktree"),
        OsStr::new("remove"),
        wt.path.as_os_str(),
    ];
    if let Err(e) = git(&wt.repo, remove) {
        tracing::warn!(path = %wt.path.display(), "keeping worktree: {e}");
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

/// Runs git in `dir` and returns its trimmed stdout.
fn git<I, S>(dir: &Path, args: I) -> Result<String, WorktreeError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(WorktreeError::Git(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ))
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
    use tempfile::TempDir;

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
        assert_eq!(run(&wt.path, &["branch", "--show-current"])?, "octo/claude");
        assert_eq!(run(&wt.repo, &["status", "--porcelain"])?, "");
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
}
