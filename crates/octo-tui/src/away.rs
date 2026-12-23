//! The rows of the "While you were away" list: what the daemon saw each agent
//! do, combined with where the agent is now.

use octo_protocol::{AgentState, AwayDigest, AwayPane, PaneId, PaneInfo, PrChecks, PrState};

use crate::age::age_label;

/// The daemon keeps this many touched files per pane, so a full list may have
/// been cut short.
const FILES_CAP: u32 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwayRow {
    pub pane: PaneId,
    pub name: String,
    pub lines: Vec<String>,
}

/// One row per pane that still exists and has something to tell: the waiting
/// ones first, then the exited, then the rest.
pub fn rows(d: &AwayDigest, panes: &[PaneInfo]) -> Vec<AwayRow> {
    let now = d.since.saturating_add(d.away_ms);
    let mut rows: Vec<(u8, AwayRow)> = d
        .panes
        .iter()
        .filter_map(|away| {
            let info = panes.iter().find(|p| p.id == away.id)?;
            row(away, info, now)
        })
        .collect();
    // Stable, so rows of the same rank stay in the digest's order.
    rows.sort_by_key(|&(rank, _)| rank);
    rows.into_iter().map(|(_, row)| row).collect()
}

/// The row of one pane and its rank, or `None` if nothing is left to say.
fn row(away: &AwayPane, info: &PaneInfo, now: u64) -> Option<(u8, AwayRow)> {
    let mut rank = 2;
    let mut lines = Vec::new();
    // Waiting and exited are only said while they still hold.
    match info.state {
        AgentState::Waiting if away.waiting => {
            rank = 0;
            let mut line = format!("waiting {}", age_label(info.state_since, now));
            if let Some(activity) = &info.activity {
                line = format!("{line}: {}", activity.text);
            }
            lines.push(line);
        }
        AgentState::Exited { code } if away.exited => {
            rank = 1;
            lines.push(match code {
                Some(code) => format!("exited (code {code})"),
                None => "exited (killed)".to_owned(),
            });
        }
        _ => {}
    }
    lines.extend(work_line(away));
    lines.extend(pr_line(away, info));
    (!lines.is_empty()).then(|| {
        let row = AwayRow {
            pane: info.id,
            name: info.name.clone(),
            lines,
        };
        (rank, row)
    })
}

/// Turns finished and files touched, e.g. `3 turns · 2 files: a.rs, b.rs`.
fn work_line(away: &AwayPane) -> Option<String> {
    let mut parts = Vec::new();
    if away.turns > 0 {
        parts.push(plural(away.turns, "turn"));
    }
    if away.files_total > 0 {
        let count = if away.files_total >= FILES_CAP {
            format!("{FILES_CAP}+ files")
        } else {
            plural(away.files_total, "file")
        };
        let mut names = away.files.join(", ");
        if away.files_total as usize > away.files.len() {
            names.push_str(", …");
        }
        parts.push(format!("{count}: {names}"));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub(crate) fn plural(n: u32, noun: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {noun}{s}")
}

/// What happened to the pull request, e.g. `PR #7 checks ✓→✗`.
fn pr_line(away: &AwayPane, info: &PaneInfo) -> Option<String> {
    let change = away.pr?;
    let (before, after) = (change.before, change.after);
    let name = match &info.pr {
        Some(pr) => format!("PR #{}", pr.number),
        None => "PR".to_owned(),
    };
    let what = match after.state {
        PrState::Merged => "merged".to_owned(),
        PrState::Closed => "closed".to_owned(),
        PrState::Open => {
            let mut parts = Vec::new();
            if before.is_some_and(|b| b.state != PrState::Open) {
                parts.push("reopened".to_owned());
            }
            let old = before.map(|b| b.checks);
            if old != Some(after.checks) && after.checks != PrChecks::None {
                let new = check_mark(after.checks);
                parts.push(match old {
                    Some(old) => format!("checks {}→{new}", check_mark(old)),
                    None => format!("checks {new}"),
                });
            }
            if after.changes_requested && !before.is_some_and(|b| b.changes_requested) {
                parts.push("changes requested".to_owned());
            }
            if after.approved && !before.is_some_and(|b| b.approved) {
                parts.push("approved".to_owned());
            }
            match (parts.is_empty(), before) {
                (false, _) => parts.join(" · "),
                (true, None) => "open".to_owned(),
                (true, Some(_)) => "updated".to_owned(),
            }
        }
    };
    Some(format!("{name} {what}"))
}

fn check_mark(checks: PrChecks) -> &'static str {
    match checks {
        PrChecks::None => "-",
        PrChecks::Pending => "…",
        PrChecks::Passing => "✓",
        PrChecks::Failing => "✗",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use octo_protocol::{Activity, ActivityKind, PrChange, PrStatus, PullRequest, WorkspaceId};

    const SINCE: u64 = 1_000;
    const AWAY_MS: u64 = 20 * 60_000;

    fn pane(id: u32, state: AgentState) -> PaneInfo {
        PaneInfo {
            id: PaneId(id),
            workspace: WorkspaceId(1),
            name: format!("p{id}"),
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
            state_since: SINCE + AWAY_MS - 12 * 60_000,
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

    fn away(id: u32) -> AwayPane {
        AwayPane {
            id: PaneId(id),
            turns: 0,
            waiting: false,
            exited: false,
            files: Vec::new(),
            files_total: 0,
            pr: None,
        }
    }

    fn digest(panes: Vec<AwayPane>) -> AwayDigest {
        AwayDigest {
            since: SINCE,
            away_ms: AWAY_MS,
            panes,
        }
    }

    fn status(state: PrState, checks: PrChecks) -> PrStatus {
        PrStatus {
            state,
            checks,
            changes_requested: false,
            approved: false,
        }
    }

    #[test]
    fn waiting_then_exited_then_the_rest() {
        let mut waiting = pane(3, AgentState::Waiting);
        waiting.activity = Some(Activity {
            kind: ActivityKind::Permission,
            text: "run rm".into(),
        });
        let panes = [
            pane(1, AgentState::Idle),
            pane(2, AgentState::Exited { code: Some(1) }),
            waiting,
        ];
        let d = digest(vec![
            AwayPane {
                turns: 1,
                ..away(1)
            },
            AwayPane {
                exited: true,
                ..away(2)
            },
            AwayPane {
                waiting: true,
                ..away(3)
            },
        ]);
        let rows = rows(&d, &panes);
        let order: Vec<_> = rows.iter().map(|r| r.pane.0).collect();
        assert_eq!(order, [3, 2, 1]);
        assert_eq!(rows[0].lines, ["waiting 12m: run rm"]);
        assert_eq!(rows[1].lines, ["exited (code 1)"]);
        assert_eq!(rows[2].lines, ["1 turn"]);
    }

    #[test]
    fn turns_and_files_share_a_line() {
        let d = digest(vec![AwayPane {
            turns: 3,
            files: vec!["a.rs".into(), "b.rs".into()],
            files_total: 14,
            ..away(1)
        }]);
        let shown = rows(&d, &[pane(1, AgentState::Idle)]);
        assert_eq!(shown[0].lines, ["3 turns · 14 files: a.rs, b.rs, …"]);

        let d = digest(vec![AwayPane {
            files: vec!["a.rs".into()],
            files_total: FILES_CAP,
            ..away(1)
        }]);
        let shown = rows(&d, &[pane(1, AgentState::Idle)]);
        assert_eq!(shown[0].lines, ["50+ files: a.rs, …"]);
    }

    #[test]
    fn pull_request_changes() {
        let mut info = pane(1, AgentState::Idle);
        info.pr = Some(PullRequest {
            number: 7,
            url: String::new(),
            branch: String::new(),
        });
        let line = |before, after| {
            let d = digest(vec![AwayPane {
                pr: Some(PrChange { before, after }),
                ..away(1)
            }]);
            rows(&d, std::slice::from_ref(&info))[0].lines[0].clone()
        };
        let passing = status(PrState::Open, PrChecks::Passing);
        let failing = status(PrState::Open, PrChecks::Failing);
        assert_eq!(line(Some(passing), failing), "PR #7 checks ✓→✗");
        assert_eq!(
            line(Some(passing), status(PrState::Merged, PrChecks::Passing)),
            "PR #7 merged"
        );
        assert_eq!(line(None, passing), "PR #7 checks ✓");
        assert_eq!(
            line(None, status(PrState::Open, PrChecks::None)),
            "PR #7 open"
        );
    }

    #[test]
    fn drops_gone_panes_and_states_that_no_longer_hold() {
        let d = digest(vec![
            AwayPane {
                turns: 1,
                ..away(9)
            },
            AwayPane {
                waiting: true,
                ..away(1)
            },
        ]);
        assert_eq!(rows(&d, &[pane(1, AgentState::Working)]), []);
    }
}
