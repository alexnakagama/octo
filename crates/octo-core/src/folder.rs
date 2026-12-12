//! Where a process is, and which project a folder belongs to. No git process
//! runs: only the filesystem is read.

use std::path::{Path, PathBuf};

/// The current folder of process `pid`; `None` if it can't be read, as on
/// systems without `/proc`. A deleted folder comes back with a ` (deleted)`
/// suffix, so check that the result is a directory.
pub(crate) fn live(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

/// The project `dir` is in: the nearest ancestor with a `.git` directory, else
/// the nearest with a `.git` file. A linked worktree inside its repository,
/// like octo's, therefore gives the main repository.
pub(crate) fn project(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|d| d.join(".git").is_dir())
        .or_else(|| dir.ancestors().find(|d| d.join(".git").is_file()))
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    #[cfg(target_os = "linux")]
    fn live_is_the_processes_folder() -> TestResult {
        assert_eq!(live(std::process::id()), Some(std::env::current_dir()?));
        Ok(())
    }

    #[test]
    fn project_of_a_subfolder_is_its_repository() -> TestResult {
        let tmp = tempfile::tempdir()?;
        let repo = tmp.path().join("api");
        std::fs::create_dir_all(repo.join(".git"))?;
        std::fs::create_dir_all(repo.join("src/bin"))?;
        assert_eq!(project(&repo.join("src/bin")), Some(repo.clone()));
        assert_eq!(project(&repo), Some(repo));
        Ok(())
    }

    #[test]
    fn project_of_a_linked_worktree_is_the_main_repository() -> TestResult {
        let tmp = tempfile::tempdir()?;
        let repo = tmp.path().join("api");
        let worktree = repo.join(".octo/worktrees/claude");
        std::fs::create_dir_all(repo.join(".git"))?;
        std::fs::create_dir_all(&worktree)?;
        std::fs::write(worktree.join(".git"), "gitdir: elsewhere\n")?;
        assert_eq!(project(&worktree), Some(repo));
        // Outside any repository, the `.git` file is all there is.
        let lone = tmp.path().join("lone");
        std::fs::create_dir_all(&lone)?;
        std::fs::write(lone.join(".git"), "gitdir: elsewhere\n")?;
        assert_eq!(project(&lone), Some(lone));
        Ok(())
    }

    #[test]
    fn no_project_outside_a_repository() -> TestResult {
        let tmp = tempfile::tempdir()?;
        assert_eq!(project(tmp.path()), None);
        Ok(())
    }
}
