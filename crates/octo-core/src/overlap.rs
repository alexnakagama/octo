//! Finds worktrees on the same base branch that change the same files.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use octo_protocol::{Overlap, PaneId};

/// Most paths listed per peer; `PaneInfo` is resent often, so it stays small.
pub(crate) const MAX_FILES: usize = 200;

/// Lockfiles: nearly every branch that adds a dependency rewrites them.
const LOCKFILES: [&str; 10] = [
    "Cargo.lock",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "uv.lock",
    "poetry.lock",
    "Gemfile.lock",
    "composer.lock",
    "go.sum",
];

/// What one pane's worktree has changed, and what it could collide with.
pub(crate) struct Work {
    pub pane: PaneId,
    pub repo: PathBuf,
    pub base_branch: String,
    pub files: Arc<BTreeSet<String>>,
}

/// The paths left out of the comparison unless configured otherwise.
pub fn default_ignore() -> Vec<String> {
    LOCKFILES.map(String::from).to_vec()
}

/// For each pane sharing changed files with others, those others, by pane id.
pub(crate) fn find(work: &[Work], ignore: &[String]) -> HashMap<PaneId, Vec<Overlap>> {
    let mut found: HashMap<PaneId, Vec<Overlap>> = HashMap::new();
    for (i, a) in work.iter().enumerate() {
        for b in &work[i + 1..] {
            if a.repo != b.repo || a.base_branch != b.base_branch {
                continue;
            }
            let mut shared = a
                .files
                .intersection(&b.files)
                .filter(|path| !ignored(path, ignore));
            let files: Vec<String> = shared.by_ref().take(MAX_FILES).cloned().collect();
            if files.is_empty() {
                continue;
            }
            let total = u32::try_from(files.len() + shared.count()).unwrap_or(u32::MAX);
            for (pane, peer) in [(a.pane, b.pane), (b.pane, a.pane)] {
                found.entry(pane).or_default().push(Overlap {
                    pane: peer,
                    files: files.clone(),
                    total,
                });
            }
        }
    }
    for peers in found.values_mut() {
        peers.sort_by_key(|overlap| overlap.pane);
    }
    found
}

/// An entry without `/` names a file anywhere; with one, it is a path from the
/// repository's root, covering everything below it too.
fn ignored(path: &str, ignore: &[String]) -> bool {
    ignore.iter().any(|entry| {
        if entry.contains('/') {
            let entry = entry.trim_end_matches('/');
            path.strip_prefix(entry)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        } else {
            path.rsplit('/').next() == Some(entry.as_str())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(pane: u32, repo: &str, base: &str, files: &[&str]) -> Work {
        Work {
            pane: PaneId(pane),
            repo: repo.into(),
            base_branch: base.into(),
            files: Arc::new(files.iter().map(|f| f.to_string()).collect()),
        }
    }

    fn overlap(pane: u32, files: &[&str]) -> Overlap {
        Overlap {
            pane: PaneId(pane),
            files: files.iter().map(|f| f.to_string()).collect(),
            total: files.len() as u32,
        }
    }

    #[test]
    fn both_panes_report_the_shared_files() {
        let found = find(
            &[
                work(1, "/r", "main", &["b.rs", "a.rs", "one.rs"]),
                work(2, "/r", "main", &["a.rs", "b.rs", "two.rs"]),
            ],
            &[],
        );
        assert_eq!(found[&PaneId(1)], [overlap(2, &["a.rs", "b.rs"])]);
        assert_eq!(found[&PaneId(2)], [overlap(1, &["a.rs", "b.rs"])]);
    }

    #[test]
    fn three_peers_are_listed_by_id() {
        let found = find(
            &[
                work(3, "/r", "main", &["a.rs"]),
                work(1, "/r", "main", &["a.rs"]),
                work(2, "/r", "main", &["a.rs"]),
            ],
            &[],
        );
        assert_eq!(
            found[&PaneId(1)],
            [overlap(2, &["a.rs"]), overlap(3, &["a.rs"])]
        );
        assert_eq!(found.len(), 3);
    }

    #[test]
    fn another_repo_or_base_branch_is_no_peer() {
        let found = find(
            &[
                work(1, "/r", "main", &["a.rs"]),
                work(2, "/other", "main", &["a.rs"]),
                work(3, "/r", "release", &["a.rs"]),
            ],
            &[],
        );
        assert!(found.is_empty());
    }

    #[test]
    fn ignored_paths_are_left_out() {
        let files = [
            "Cargo.lock",
            "web/yarn.lock",
            "gen/api/a.rs",
            "docs/notes.md",
            "generated.rs",
        ];
        let mut ignore = default_ignore();
        ignore.extend(["gen/".to_string(), "docs/notes.md".to_string()]);
        let found = find(
            &[work(1, "/r", "main", &files), work(2, "/r", "main", &files)],
            &ignore,
        );
        assert_eq!(found[&PaneId(1)], [overlap(2, &["generated.rs"])]);
    }

    #[test]
    fn a_long_list_is_cut_but_counted() {
        let names: Vec<String> = (0..MAX_FILES + 5).map(|i| format!("{i:04}.rs")).collect();
        let files: Vec<&str> = names.iter().map(String::as_str).collect();
        let found = find(
            &[work(1, "/r", "main", &files), work(2, "/r", "main", &files)],
            &[],
        );
        let overlap = &found[&PaneId(2)][0];
        assert_eq!(overlap.files.len(), MAX_FILES);
        assert_eq!(overlap.total as usize, MAX_FILES + 5);
    }
}
