//! What the welcome screen says about a folder: its repository, and the tools
//! that aren't ready. Nothing here writes.

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use octo_protocol::{GithubStatus, RepoInfo};

use crate::issue;
use crate::profile::AgentProfile;
use crate::worktree::{WorktreeError, current_branch, git};

/// What can be told about `dir` without the network.
pub(crate) fn repo_info(dir: &Path, profiles: &[AgentProfile]) -> RepoInfo {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let missing_profiles = profiles
        .iter()
        .filter(|profile| {
            let Some(program) = profile.command.first() else {
                return false;
            };
            // The pane gets the profile's `PATH`, if it sets one.
            let path = profile
                .env
                .iter()
                .rev()
                .find(|(key, _)| key == "PATH")
                .map_or(path.as_os_str(), |(_, value)| OsStr::new(value));
            // A relative path is relative to where the pane starts.
            let found = if program.contains('/') {
                dir.join(program).to_str().is_some_and(|p| on_path(p, path))
            } else {
                on_path(program, path)
            };
            !found
        })
        .map(|profile| profile.name.clone())
        .collect();
    let mut info = RepoInfo {
        git_missing: !on_path("git", &path),
        missing_profiles,
        ..RepoInfo::default()
    };
    info.repo = git(dir, ["rev-parse", "--is-inside-work-tree"]).is_ok_and(|out| out == "true");
    if info.repo {
        info.branch = current_branch(dir);
        // Without optional locks, so as not to get in an agent's way.
        let status = git(
            dir,
            [
                "--no-optional-locks",
                "status",
                "--porcelain",
                "--untracked-files=normal",
            ],
        );
        match status {
            Ok(status) => {
                info.changed = u32::try_from(status.lines().count()).unwrap_or(u32::MAX);
            }
            Err(e) => tracing::debug!("counting changed files: {e}"),
        }
    }
    info
}

/// What GitHub says about the repository `dir` is in. Runs `gh`, so it can
/// take a while.
pub(crate) fn github_status(gh: &Path, dir: &Path) -> GithubStatus {
    if !has_github_remote(dir) {
        return GithubStatus::NoRemote;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    if !gh.to_str().is_some_and(|gh| on_path(gh, &path)) {
        return GithubStatus::NotInstalled;
    }
    match issue::list(gh, dir) {
        Ok(issues) => GithubStatus::OpenIssues(u32::try_from(issues.len()).unwrap_or(u32::MAX)),
        Err(e) => failure(&e),
    }
}

fn failure(e: &WorktreeError) -> GithubStatus {
    // How gh's error says to log in.
    if e.to_string().contains("gh auth login") {
        GithubStatus::NotLoggedIn
    } else {
        tracing::debug!("asking gh for issues: {e}");
        GithubStatus::Unavailable
    }
}

fn has_github_remote(dir: &Path) -> bool {
    git(dir, ["remote", "-v"]).is_ok_and(|remotes| {
        remotes
            .lines()
            .filter_map(|line| line.split_whitespace().nth(1))
            .any(is_github_url)
    })
}

/// Whether a remote's URL, in either of git's forms, is on `github.com`.
fn is_github_url(url: &str) -> bool {
    let authority = match url.split_once("://") {
        Some((_, rest)) => rest.split('/').next(),
        // `[user@]host:path`; a `/` before the `:` makes it a local path.
        None => url
            .split_once(':')
            .map(|(host, _)| host)
            .filter(|host| !host.contains('/')),
    };
    authority.is_some_and(|authority| {
        let host = authority.rsplit('@').next().unwrap_or(authority);
        let host = host.split(':').next().unwrap_or(host);
        host.eq_ignore_ascii_case("github.com") || host.eq_ignore_ascii_case("ssh.github.com")
    })
}

/// Whether `program` is an executable file: looked up in `path`, or checked
/// directly if it contains a `/`.
fn on_path(program: &str, path: &OsStr) -> bool {
    let executable = |file: &Path| {
        std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        executable(Path::new(program))
    } else {
        std::env::split_paths(path).any(|dir| executable(&dir.join(program)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pr::tests::Fixture;
    use crate::profile::{AgentHooks, PromptMode};
    use crate::worktree::tests::{repo, run};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn profile(name: &str, program: &str, path: Option<&Path>) -> AgentProfile {
        AgentProfile {
            name: name.into(),
            command: vec![program.into()],
            hooks: AgentHooks::None,
            env: path
                .map(|p| vec![("PATH".into(), p.to_string_lossy().into_owned())])
                .unwrap_or_default(),
            prompt: PromptMode::Typed,
        }
    }

    #[test]
    fn reads_the_branch_and_counts_changes() -> TestResult {
        let dir = repo()?;
        run(dir.path(), &["checkout", "--quiet", "-b", "topic"])?;
        std::fs::write(dir.path().join("a"), "a")?;
        std::fs::write(dir.path().join("b"), "b")?;
        let info = repo_info(dir.path(), &[]);
        assert!(info.repo && !info.git_missing);
        assert_eq!(info.branch.as_deref(), Some("topic"));
        assert_eq!(info.changed, 2);

        run(dir.path(), &["checkout", "--quiet", "--detach"])?;
        assert_eq!(repo_info(dir.path(), &[]).branch, None);
        Ok(())
    }

    #[test]
    fn outside_a_repository_there_is_only_the_folder() -> TestResult {
        let dir = tempfile::tempdir()?;
        assert_eq!(repo_info(dir.path(), &[]), RepoInfo::default());
        Ok(())
    }

    #[test]
    fn missing_commands_are_named() -> TestResult {
        let dir = tempfile::tempdir()?;
        let tool = dir.path().join("tool");
        std::fs::write(&tool, "")?;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755))?;
        std::fs::write(dir.path().join("data"), "")?;

        let profiles = [
            profile("here", "sh", None),
            profile("gone", "octo-no-such-program", None),
            profile("own-path", "tool", Some(dir.path())),
            profile("not-on-own-path", "sh", Some(dir.path())),
            profile("relative", "./tool", None),
            profile("not-executable", "./data", None),
        ];
        assert_eq!(
            repo_info(dir.path(), &profiles).missing_profiles,
            ["gone", "not-on-own-path", "not-executable"]
        );
        Ok(())
    }

    /// A fixture whose repository also has a remote on GitHub.
    fn on_github() -> Result<Fixture, Box<dyn std::error::Error>> {
        let fixture = Fixture::new()?;
        let url = "git@github.com:o/r.git";
        run(fixture.repo.path(), &["remote", "add", "hub", url])?;
        Ok(fixture)
    }

    #[test]
    fn github_urls_are_told_apart() {
        for url in [
            "git@github.com:o/r.git",
            "github.com:o/r",
            "https://github.com/o/r",
            "https://token@GitHub.com/o/r.git",
            "ssh://git@ssh.github.com:443/o/r.git",
        ] {
            assert!(is_github_url(url), "{url}");
        }
        for url in [
            "/srv/github.com:o/r",
            "../r",
            "file:///github.com/r",
            "https://github.example.com/o/r",
            "https://example.com/github.com/r",
            "git@gitlab.com:o/r.git",
        ] {
            assert!(!is_github_url(url), "{url}");
        }
    }

    #[test]
    fn launch_status_counts_the_open_issues() -> TestResult {
        let fixture = on_github()?;
        let issue = r#"{"number":3,"title":"t","labels":[],"assignees":[],"updatedAt":""}"#;
        fixture.set("list", &format!("[{issue},{issue}]"))?;
        assert_eq!(
            github_status(&fixture.gh(), fixture.repo.path()),
            GithubStatus::OpenIssues(2)
        );
        Ok(())
    }

    #[test]
    fn without_a_github_remote_gh_is_not_run() -> TestResult {
        let fixture = Fixture::new()?;
        assert_eq!(
            github_status(Path::new("octo-no-such-gh"), fixture.repo.path()),
            GithubStatus::NoRemote
        );
        Ok(())
    }

    #[test]
    fn gh_that_cannot_answer_is_a_value() -> TestResult {
        let fixture = on_github()?;
        let dir = fixture.repo.path();
        assert_eq!(
            github_status(Path::new("octo-no-such-gh"), dir),
            GithubStatus::NotInstalled
        );
        assert_eq!(
            github_status(Path::new("false"), dir),
            GithubStatus::Unavailable
        );
        let logged_out = WorktreeError::Refused(
            "To get started with GitHub CLI, please run:  gh auth login".into(),
        );
        assert_eq!(failure(&logged_out), GithubStatus::NotLoggedIn);
        Ok(())
    }
}
