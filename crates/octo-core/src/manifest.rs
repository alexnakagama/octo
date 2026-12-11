//! The saved list of panes, so they survive a daemon restart. Plain files
//! only; the caller decides when to load and save.

use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Bump on every incompatible change to the types below.
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    /// Repositories that have had worktree panes, searched for worktrees that
    /// no saved pane owns.
    pub repos: Vec<PathBuf>,
    pub panes: Vec<SavedPane>,
}

impl Default for Manifest {
    fn default() -> Self {
        Manifest {
            version: VERSION,
            repos: Vec::new(),
            panes: Vec::new(),
        }
    }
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
    #[error("unsupported manifest version {0} (expected {VERSION})")]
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
    if version != VERSION {
        return Err(ManifestError::Version(version));
    }
    Ok(serde_json::from_slice(&bytes)?)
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
            }],
            ..Manifest::default()
        }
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
