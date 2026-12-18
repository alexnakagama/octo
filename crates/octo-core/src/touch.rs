//! The files an agent's hooks report changing.

use std::path::Path;

use octo_protocol::FileTouch;

/// Most files remembered per pane; `PaneInfo` is resent often.
pub(crate) const MAX_TOUCHES: usize = 50;

/// `path` without the first of `roots` it is under, so that it reads like
/// git's paths; `path` itself if it is under none.
pub(crate) fn relative(path: &str, roots: &[&Path]) -> String {
    let path_ref = Path::new(path);
    // A symlink (macOS `/var`) can hide the prefix. The file may not exist
    // yet, so only its directory is resolved.
    let resolved = path_ref
        .parent()
        .and_then(|dir| dir.canonicalize().ok())
        .zip(path_ref.file_name())
        .map(|(dir, name)| dir.join(name));
    roots
        .iter()
        .find_map(|root| {
            let under = |path: &Path, root: &Path| {
                let rest = path.strip_prefix(root).ok()?;
                (!rest.as_os_str().is_empty()).then(|| rest.to_string_lossy().into_owned())
            };
            under(path_ref, root)
                .or_else(|| under(resolved.as_deref()?, &root.canonicalize().ok()?))
        })
        .unwrap_or_else(|| path.to_owned())
}

/// Moves `path` to the front of `list`, newest first.
pub(crate) fn record(list: &mut Vec<FileTouch>, path: String, at: u64) {
    list.retain(|touch| touch.path != path);
    list.insert(0, FileTouch { path, at });
    list.truncate(MAX_TOUCHES);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_strips_the_worktree() {
        let roots = [Path::new("/repo/.octo/wt"), Path::new("/repo")];
        assert_eq!(relative("/repo/.octo/wt/src/a.rs", &roots), "src/a.rs");
        assert_eq!(relative("/repo/b.rs", &roots), "b.rs");
    }

    #[cfg(unix)]
    #[test]
    fn relative_sees_through_a_symlinked_root() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let file = link.join("new.rs");
        assert_eq!(relative(&file.to_string_lossy(), &[&real]), "new.rs");
    }

    #[test]
    fn relative_keeps_outside_paths() {
        let roots = [Path::new("/repo")];
        assert_eq!(relative("/etc/hosts", &roots), "/etc/hosts");
        assert_eq!(relative("/repository/a.rs", &roots), "/repository/a.rs");
    }

    #[test]
    fn record_moves_a_repeat_to_the_front() {
        let mut list = Vec::new();
        record(&mut list, "a".into(), 1);
        record(&mut list, "b".into(), 2);
        record(&mut list, "a".into(), 3);
        let got: Vec<_> = list.iter().map(|t| (t.path.as_str(), t.at)).collect();
        assert_eq!(got, [("a", 3), ("b", 2)]);
    }

    #[test]
    fn record_caps_the_list() {
        let mut list = Vec::new();
        for n in 0..=MAX_TOUCHES {
            record(&mut list, n.to_string(), 0);
        }
        assert_eq!(list.len(), MAX_TOUCHES);
        assert_eq!(list[0].path, MAX_TOUCHES.to_string());
    }
}
