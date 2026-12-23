//! What happened while no client was attached.

use std::collections::HashMap;

use octo_protocol::{AgentState, AwayDigest, AwayPane, PaneId, PaneInfo, PrChange, PrStatus};

/// Most file names sent per pane.
const MAX_FILES: usize = 8;

/// Collects what the digest needs from the time the last client detaches.
/// Only finished turns have to be watched; the rest is read off the panes when
/// the log is taken.
#[derive(Debug, Default)]
pub(crate) struct AwayLog(Option<Started>);

#[derive(Debug)]
struct Started {
    since: u64,
    panes: HashMap<PaneId, Seen>,
}

#[derive(Debug)]
struct Seen {
    state: AgentState,
    /// The pull request status when the log was started.
    pr: Option<PrStatus>,
    turns: u32,
}

impl Seen {
    fn new(state: AgentState, pr: Option<PrStatus>) -> Self {
        Seen {
            state,
            pr,
            turns: 0,
        }
    }
}

impl AwayLog {
    pub(crate) fn start(&mut self, now_ms: u64, panes: &[PaneInfo]) {
        self.0 = Some(Started {
            since: now_ms,
            panes: panes
                .iter()
                .map(|p| (p.id, Seen::new(p.state, p.pr_status)))
                .collect(),
        });
    }

    /// Counts a turn if the pane just finished one. Does nothing unless the
    /// log was started.
    pub(crate) fn observe(&mut self, info: &PaneInfo) {
        let Some(started) = &mut self.0 else { return };
        // A pane spawned since the start had no pull request status then.
        let seen = started
            .panes
            .entry(info.id)
            .or_insert_with(|| Seen::new(info.state, None));
        if seen.state == AgentState::Working
            && matches!(info.state, AgentState::Waiting | AgentState::Idle)
        {
            seen.turns = seen.turns.saturating_add(1);
        }
        seen.state = info.state;
    }

    /// The digest of `panes`, or `None` if the log wasn't started or nothing
    /// happened. Stops the log.
    pub(crate) fn take(&mut self, now_ms: u64, panes: &[PaneInfo]) -> Option<AwayDigest> {
        let Started { since, panes: seen } = self.0.take()?;
        let changed: Vec<AwayPane> = panes
            .iter()
            .filter_map(|info| digest(info, seen.get(&info.id), since))
            .collect();
        (!changed.is_empty()).then(|| AwayDigest {
            since,
            away_ms: now_ms.saturating_sub(since),
            panes: changed,
        })
    }
}

/// What `info` did since `since`, or `None` if it did nothing.
fn digest(info: &PaneInfo, seen: Option<&Seen>, since: u64) -> Option<AwayPane> {
    let turns = seen.map_or(0, |s| s.turns);
    let recent = info.state_since >= since;
    let waiting = info.state == AgentState::Waiting;
    let exited = recent && info.state.is_exited();
    // Newest first already.
    let touched = info.touched.iter().filter(|t| t.at >= since);
    let files_total = u32::try_from(touched.clone().count()).unwrap_or(u32::MAX);
    let before = seen.and_then(|s| s.pr);
    let pr = info
        .pr_status
        .filter(|&after| before != Some(after))
        .map(|after| PrChange { before, after });
    let changed = turns > 0 || (waiting && recent) || exited || files_total > 0 || pr.is_some();
    changed.then(|| AwayPane {
        id: info.id,
        turns,
        waiting,
        exited,
        files: touched.take(MAX_FILES).map(|t| t.path.clone()).collect(),
        files_total,
        pr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use octo_protocol::{FileTouch, PrChecks, PrState, WorkspaceId};

    const SINCE: u64 = 1_000;

    fn pane(id: u32, state: AgentState) -> PaneInfo {
        PaneInfo {
            id: PaneId(id),
            workspace: WorkspaceId(1),
            name: "claude".to_owned(),
            profile: "claude".into(),
            command: Vec::new(),
            cwd: None,
            state,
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
            touched: Vec::new(),
            changed_files: Vec::new(),
            issue: None,
            order: 0,
            pinned: false,
        }
    }

    fn started(panes: &[PaneInfo]) -> AwayLog {
        let mut log = AwayLog::default();
        log.start(SINCE, panes);
        log
    }

    fn status(checks: PrChecks) -> PrStatus {
        PrStatus {
            state: PrState::Open,
            checks,
            changes_requested: false,
            approved: false,
        }
    }

    #[test]
    fn counts_finished_turns() {
        let mut log = started(&[pane(1, AgentState::Working)]);
        for state in [
            AgentState::Waiting,
            AgentState::Idle,
            AgentState::Working,
            AgentState::Idle,
        ] {
            log.observe(&pane(1, state));
        }
        let digest = log.take(SINCE + 500, &[pane(1, AgentState::Idle)]).unwrap();
        assert_eq!(digest.since, SINCE);
        assert_eq!(digest.away_ms, 500);
        assert_eq!(digest.panes[0].turns, 2);
    }

    #[test]
    fn a_pane_spawned_while_away_counts() {
        let mut log = started(&[]);
        log.observe(&pane(2, AgentState::Working));
        log.observe(&pane(2, AgentState::Idle));
        let digest = log.take(SINCE, &[pane(2, AgentState::Idle)]).unwrap();
        assert_eq!(digest.panes[0].turns, 1);
    }

    #[test]
    fn nothing_without_a_start_or_a_change() {
        let panes = [pane(1, AgentState::Waiting)];
        let mut log = AwayLog::default();
        log.observe(&panes[0]);
        assert_eq!(log.take(SINCE, &panes), None);
        // Waiting since before the client left.
        let mut log = started(&panes);
        assert_eq!(log.take(SINCE + 1, &panes), None);
    }

    #[test]
    fn taking_stops_the_log() {
        let mut waiting = pane(1, AgentState::Waiting);
        waiting.state_since = SINCE;
        let mut log = started(&[]);
        assert!(log.take(SINCE, std::slice::from_ref(&waiting)).is_some());
        assert_eq!(log.take(SINCE, &[waiting]), None);
    }

    #[test]
    fn reports_exits_files_and_pull_request_changes() {
        let mut before = pane(1, AgentState::Idle);
        before.pr_status = Some(status(PrChecks::Passing));
        let mut log = started(&[before]);

        let mut after = pane(1, AgentState::Exited { code: Some(1) });
        after.state_since = SINCE + 1;
        after.pr_status = Some(status(PrChecks::Failing));
        // Newest first; the last one was touched before the client left.
        after.touched = (0..10)
            .map(|i| FileTouch {
                path: format!("{i}.rs"),
                at: SINCE + 20 - i,
            })
            .chain([FileTouch {
                path: "old.rs".to_owned(),
                at: SINCE - 1,
            }])
            .collect();
        let digest = log.take(SINCE + 30, &[after]).unwrap();
        let pane = &digest.panes[0];
        assert!(pane.exited);
        assert!(!pane.waiting);
        assert_eq!(pane.files_total, 10);
        assert_eq!(pane.files.len(), MAX_FILES);
        assert_eq!(pane.files[0], "0.rs");
        assert_eq!(
            pane.pr,
            Some(PrChange {
                before: Some(status(PrChecks::Passing)),
                after: status(PrChecks::Failing),
            })
        );
    }
}
