//! The saved list of panes, so they survive a daemon restart. Plain files
//! only; the caller decides when to load and save.

use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use octo_protocol::PullRequest;
use serde::{Deserialize, Serialize};

/// Bump on every incompatible change to the types below.
pub const VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    /// Repositories that have had worktree panes, searched for worktrees that
    /// no saved pane owns.
    pub repos: Vec<PathBuf>,
    /// Empty means the engine keeps its default `main` workspace.
    #[serde(default)]
    pub workspaces: Vec<SavedWorkspace>,
    pub panes: Vec<SavedPane>,
}

impl Default for Manifest {
    fn default() -> Self {
        Manifest {
            version: VERSION,
            repos: Vec::new(),
            workspaces: Vec::new(),
            panes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedWorkspace {
    pub name: String,
    pub cwd: Option<String>,
    /// Whether octo may still rename it after a project. False in manifests
    /// from before that, so their names stay.
    #[serde(default)]
    pub auto_named: bool,
}

/// What it takes to start a pane again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPane {
    pub name: String,
    /// Agent profile name.
    pub profile: String,
    /// Command that was asked for instead of the profile's own; usually
    /// empty, so that a restore picks up the profile as it is by then.
    pub command: Vec<String>,
    pub cwd: Option<String>,
    pub worktree: Option<SavedWorktree>,
    /// The agent's own conversation id, if it reported one.
    pub agent_session: Option<String>,
    /// Index into [`Manifest::workspaces`].
    #[serde(default)]
    pub workspace: usize,
    /// The pull request opened from the worktree.
    #[serde(default)]
    pub pr: Option<PullRequest>,
    /// The GitHub issue it was started from.
    #[serde(default)]
    pub issue: Option<u64>,
    /// Whether the user keeps it at the top of its workspace.
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedWorktree {
    pub repo: PathBuf,
    pub path: PathBuf,
    pub branch: String,
    /// Commit the branch started at.
    pub base: String,
    pub base_branch: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("unsupported manifest version {0} (expected 1 or {VERSION})")]
    Version(u32),
    #[error("invalid manifest: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("i/o error: {0}")]
    Io(#[from] io::Error),
}

/// Reads the manifest at `path`. A missing file is an empty manifest.
pub fn load(path: &Path) -> Result<Manifest, ManifestError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Manifest::default()),
        Err(e) => return Err(e.into()),
    };
    // The version first: another version need not parse as this one.
    #[derive(Deserialize)]
    struct Header {
        version: u32,
    }
    let Header { version } = serde_json::from_slice(&bytes)?;
    if version != 1 && version != VERSION {
        return Err(ManifestError::Version(version));
    }
    let mut manifest: Manifest = serde_json::from_slice(&bytes)?;
    if version == 1 {
        // Version 1 had no workspaces: every pane goes into one `main`.
        manifest.version = VERSION;
        manifest.workspaces = vec![SavedWorkspace {
            name: "main".to_string(),
            cwd: None,
            auto_named: false,
        }];
    }
    Ok(manifest)
}

/// Replaces the manifest at `path` atomically, creating its directory.
pub fn save(path: &Path, manifest: &Manifest) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    let mut json = serde_json::to_vec_pretty(manifest)?;
    json.push(b'\n');
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(&json)?;
    // So a crash can't leave an empty file behind the rename.
    file.sync_all()?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn sample() -> Manifest {
        Manifest {
            repos: vec!["/repo".into()],
            panes: vec![SavedPane {
                name: "claude".into(),
                profile: "claude".into(),
                command: vec!["claude".into()],
                cwd: Some("/repo/.octo/worktrees/claude".into()),
                worktree: Some(SavedWorktree {
                    repo: "/repo".into(),
                    path: "/repo/.octo/worktrees/claude".into(),
                    branch: "octo/claude".into(),
                    base: "abc123".into(),
                    base_branch: Some("main".into()),
                }),
                agent_session: Some("session-1".into()),
                workspace: 1,
                pr: Some(PullRequest {
                    number: 7,
                    url: "https://github.com/o/r/pull/7".into(),
                    branch: "octo/claude".into(),
                }),
                issue: Some(3),
                pinned: true,
            }],
            workspaces: vec![
                SavedWorkspace {
                    name: "main".into(),
                    cwd: None,
                    auto_named: false,
                },
                SavedWorkspace {
                    name: "api".into(),
                    cwd: Some("/repo".into()),
                    auto_named: true,
                },
            ],
            ..Manifest::default()
        }
    }

    #[test]
    fn roundtrips_workspaces() -> TestResult {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("m.json");
        save(&path, &sample())?;
        let loaded = load(&path)?;
        assert_eq!(loaded.workspaces[1].name, "api");
        assert!(loaded.workspaces[1].auto_named);
        assert_eq!(loaded.panes[0].workspace, 1);
        Ok(())
    }

    #[test]
    fn loads_v1_into_one_workspace() -> TestResult {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("m.json");
        std::fs::write(
            &path,
            r#"{"version":1,"repos":[],"panes":[{"name":"a","profile":"shell","command":[],"cwd":null,"worktree":null,"agent_session":null}]}"#,
        )?;
        let loaded = load(&path)?;
        assert_eq!(loaded.version, VERSION);
        assert_eq!(loaded.workspaces.len(), 1);
        assert_eq!(loaded.workspaces[0].name, "main");
        assert_eq!(loaded.panes[0].workspace, 0);
        Ok(())
    }

    #[test]
    fn loads_a_pane_saved_before_pull_requests() -> TestResult {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("m.json");
        std::fs::write(
            &path,
            r#"{"version":2,"repos":[],"panes":[{"name":"a","profile":"shell","command":[],"cwd":null,"worktree":null,"agent_session":null,"workspace":0}]}"#,
        )?;
        assert_eq!(load(&path)?.panes[0].pr, None);
        assert!(!load(&path)?.panes[0].pinned);
        Ok(())
    }

    #[test]
    fn manifest_round_trips_and_creates_a_private_directory() -> TestResult {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("state/octo");
        let path = dir.join("s.panes.json");

        save(&path, &Manifest::default())?;
        save(&path, &sample())?;

        assert_eq!(load(&path)?, sample());
        assert_eq!(std::fs::metadata(&dir)?.permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::read_dir(&dir)?.count(), 1);
        Ok(())
    }

    #[test]
    fn a_missing_manifest_is_empty() -> TestResult {
        let tmp = tempfile::tempdir()?;
        assert_eq!(load(&tmp.path().join("none.json"))?, Manifest::default());
        Ok(())
    }

    #[test]
    fn an_unknown_version_or_garbage_is_an_error() -> TestResult {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("s.panes.json");

        std::fs::write(&path, r#"{"version": 99, "shape": "new"}"#)?;
        assert!(matches!(load(&path), Err(ManifestError::Version(99))));

        std::fs::write(&path, "not json")?;
        assert!(matches!(load(&path), Err(ManifestError::Parse(_))));
        Ok(())
    }
}
