//! The rows of the file view: which agents are changing which files, from
//! their hooks' touches and git's changed files.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use octo_protocol::{PaneId, PaneInfo, WorkspaceId};

/// Older touches are dropped, unless git still reports the file.
const RECENT_MS: u64 = 30 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub workspace: WorkspaceId,
    pub path: String,
    /// Each agent with its last touch in ms, newest first; `None` = git only.
    pub agents: Vec<(PaneId, Option<u64>)>,
    /// The newest touch of any agent.
    pub last: Option<u64>,
    /// Two or more agents are on the file.
    pub shared: bool,
}

/// One row per file and workspace: the newest touched first, then the files
/// only git reports, by path.
pub fn rows<'a>(panes: impl IntoIterator<Item = &'a PaneInfo>, now: u64) -> Vec<FileRow> {
    let mut files: BTreeMap<(&str, u32), BTreeMap<u32, Option<u64>>> = BTreeMap::new();
    for pane in panes {
        for path in &pane.changed_files {
            let agents = files.entry((path, pane.workspace.0)).or_default();
            agents.entry(pane.id.0).or_default();
        }
        for touch in &pane.touched {
            if now.saturating_sub(touch.at) > RECENT_MS && !pane.changed_files.contains(&touch.path)
            {
                continue;
            }
            let agents = files.entry((&touch.path, pane.workspace.0)).or_default();
            let at = agents.entry(pane.id.0).or_default();
            *at = (*at).max(Some(touch.at));
        }
    }
    let mut rows: Vec<FileRow> = files
        .into_iter()
        .map(|((path, workspace), agents)| {
            let mut agents: Vec<_> = agents
                .into_iter()
                .map(|(pane, at)| (PaneId(pane), at))
                .collect();
            agents.sort_by_key(|&(_, at)| Reverse(at));
            FileRow {
                workspace: WorkspaceId(workspace),
                path: path.to_owned(),
                last: agents.first().and_then(|&(_, at)| at),
                shared: agents.len() > 1,
                agents,
            }
        })
        .collect();
    // Stable, so rows with the same time stay in path order.
    rows.sort_by_key(|row| Reverse(row.last));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use octo_protocol::{AgentState, FileTouch};

    const NOW: u64 = 10 * RECENT_MS;

    fn pane(id: u32, workspace: u32, touched: &[(&str, u64)], changed: &[&str]) -> PaneInfo {
        PaneInfo {
            id: PaneId(id),
            workspace: WorkspaceId(workspace),
            name: format!("p{id}"),
            profile: "shell".into(),
            command: vec!["sh".into()],
            cwd: None,
            state: AgentState::Working,
            title: None,
            branch: None,
            changes: None,
            base: None,
            overlaps: Vec::new(),
            pr: None,
            pr_status: None,
            restored: false,
            state_since: 0,
            spawned_at: 0,
            activity: None,
            todos: None,
            subagents: Vec::new(),
            queued: Vec::new(),
            usage: None,
            touched: touched
                .iter()
                .map(|&(path, ago)| FileTouch {
                    path: path.into(),
                    at: NOW - ago,
                })
                .collect(),
            changed_files: changed.iter().map(|&p| p.into()).collect(),
            issue: None,
            order: 0,
            pinned: false,
        }
    }

    fn paths(rows: &[FileRow]) -> Vec<&str> {
        rows.iter().map(|r| r.path.as_str()).collect()
    }

    #[test]
    fn rows_merge_touch_and_git() {
        let p = pane(1, 1, &[("b", 5), ("c", 1)], &["z", "a", "b"]);
        let rows = rows([&p], NOW);
        assert_eq!(paths(&rows), ["c", "b", "a", "z"]);
        assert_eq!(rows[1].agents, [(PaneId(1), Some(NOW - 5))]);
        assert_eq!(rows[2].agents, [(PaneId(1), None)]);
        assert_eq!(rows[2].last, None);
        assert!(rows.iter().all(|r| !r.shared));
    }

    #[test]
    fn two_agents_on_one_file_are_shared() {
        let panes = [
            pane(1, 1, &[], &["a"]),
            pane(2, 1, &[("a", 9)], &[]),
            pane(3, 1, &[("a", 2)], &[]),
        ];
        let rows = rows(&panes, NOW);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].shared);
        assert_eq!(rows[0].last, Some(NOW - 2));
        assert_eq!(
            rows[0].agents,
            [
                (PaneId(3), Some(NOW - 2)),
                (PaneId(2), Some(NOW - 9)),
                (PaneId(1), None),
            ]
        );
    }

    #[test]
    fn same_path_in_two_workspaces_stays_apart() {
        let panes = [pane(1, 1, &[("a", 1)], &[]), pane(2, 2, &[("a", 2)], &[])];
        let rows = rows(&panes, NOW);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].workspace, WorkspaceId(1));
        assert_eq!(rows[1].workspace, WorkspaceId(2));
        assert!(rows.iter().all(|r| !r.shared));
    }

    #[test]
    fn old_touches_drop_unless_changed() {
        let old = RECENT_MS + 1;
        let p = pane(1, 1, &[("gone", old), ("kept", old)], &["kept"]);
        let rows = rows([&p], NOW);
        assert_eq!(paths(&rows), ["kept"]);
        assert_eq!(rows[0].last, Some(NOW - old));
    }
}
