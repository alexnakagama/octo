//! The columns of the board view: where each agent's card goes, from what
//! `PaneInfo` says about it.

use octo_protocol::{ActivityKind, AgentState, PaneInfo, PrState};
use ratatui::layout::Rect;

use crate::app::is_shell;

/// The board's columns, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Column {
    Working,
    NeedsYou,
    /// Changes to review, without a pull request.
    Review,
    PrOpen,
    Merged,
}

impl Column {
    pub const ALL: [Column; 5] = [
        Column::Working,
        Column::NeedsYou,
        Column::Review,
        Column::PrOpen,
        Column::Merged,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Column::Working => "Working",
            Column::NeedsYou => "Needs you",
            Column::Review => "Ready to review",
            Column::PrOpen => "PR open",
            Column::Merged => "Merged",
        }
    }

    /// The column of a pane's card; `None` for a shell, and for an agent with
    /// nothing to show.
    pub fn of(info: &PaneInfo) -> Option<Column> {
        if is_shell(info) {
            return None;
        }
        let trouble = info.pr_status.and_then(|s| s.trouble()).is_some();
        let waiting = info.state == AgentState::Waiting;
        // A finished turn is `Waiting` too, but there may be work to look at.
        let turn_done = info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::TurnDone);
        match info.state {
            AgentState::Working => return Some(Column::Working),
            AgentState::Starting if !info.needs_attention() => return Some(Column::Working),
            AgentState::Starting => return Some(Column::NeedsYou),
            _ => {}
        }
        if waiting && !turn_done {
            Some(Column::NeedsYou)
        } else if info.pr_status.is_some_and(|s| s.state == PrState::Merged) {
            Some(Column::Merged)
        } else if trouble {
            Some(Column::NeedsYou)
        } else if info.pr.is_some() && !info.pr_status.is_some_and(|s| s.state == PrState::Closed) {
            Some(Column::PrOpen)
        } else if info.branch.is_some() && info.changes.is_some_and(|c| c.files > 0) {
            Some(Column::Review)
        } else if waiting {
            Some(Column::NeedsYou)
        } else {
            None
        }
    }
}

/// Rows of a card, borders included.
const CARD_HEIGHT: u16 = 4;
/// The narrowest a column gets before the board is shown as a list.
const MIN_COLUMN: u16 = 24;
const MIN_HEIGHT: u16 = 8;

/// Where column `column` goes in `area`, heading and footer rows included.
pub fn column_area(area: Rect, column: usize) -> Rect {
    let width = area.width / Column::ALL.len() as u16;
    Rect {
        x: area.x + width * column as u16,
        width,
        ..area
    }
}

/// The cards that fit in `area`, as (column, row, card), for columns of `lens`
/// cards; `selected` is a (column, row), and its column scrolls to show it.
/// The first row of `area` is for the headings and the last for the footer.
/// `None` when the area is too small for columns.
pub fn layout(
    area: Rect,
    lens: [usize; 5],
    selected: Option<(usize, usize)>,
) -> Option<Vec<(usize, usize, Rect)>> {
    if column_area(area, 0).width < MIN_COLUMN || area.height < MIN_HEIGHT {
        return None;
    }
    let room = area.height - 2;
    let mut cards = Vec::new();
    for (column, len) in lens.into_iter().enumerate() {
        let mut fit = usize::from(room / CARD_HEIGHT);
        if len > fit {
            // A row is left to say how many are cut.
            fit = usize::from((room - 1) / CARD_HEIGHT);
        }
        let first = match selected {
            Some((c, row)) if c == column => (row + 1).saturating_sub(fit),
            _ => 0,
        };
        let place = column_area(area, column);
        for (slot, row) in (first..len).take(fit).enumerate() {
            let card = Rect {
                y: area.y + 1 + slot as u16 * CARD_HEIGHT,
                height: CARD_HEIGHT,
                ..place
            };
            cards.push((column, row, card));
        }
    }
    Some(cards)
}

#[cfg(test)]
mod tests {
    use super::*;
    use octo_protocol::{Activity, DiffStat, PaneId, PrChecks, PrStatus, PullRequest, WorkspaceId};

    const EXITED: AgentState = AgentState::Exited { code: Some(0) };

    fn pane(state: AgentState) -> PaneInfo {
        PaneInfo {
            id: PaneId(1),
            workspace: WorkspaceId(1),
            name: "p1".into(),
            profile: "claude".into(),
            command: vec!["claude".into()],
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

    fn doing(mut info: PaneInfo, kind: ActivityKind) -> PaneInfo {
        info.activity = Some(Activity {
            kind,
            text: String::new(),
        });
        info
    }

    fn changed(mut info: PaneInfo, files: u32) -> PaneInfo {
        info.branch = Some("octo/p1".into());
        info.changes = Some(DiffStat {
            files,
            insertions: 0,
            deletions: 0,
        });
        info
    }

    fn with_pr(mut info: PaneInfo, status: Option<(PrState, PrChecks, bool)>) -> PaneInfo {
        info.pr = Some(PullRequest {
            number: 1,
            url: String::new(),
            branch: "p1".into(),
        });
        info.pr_status = status.map(|(state, checks, changes_requested)| PrStatus {
            state,
            checks,
            changes_requested,
            approved: false,
        });
        info
    }

    const OPEN: Option<(PrState, PrChecks, bool)> = Some((PrState::Open, PrChecks::Passing, false));
    const FAILING: Option<(PrState, PrChecks, bool)> =
        Some((PrState::Open, PrChecks::Failing, false));
    const WANTS: Option<(PrState, PrChecks, bool)> = Some((PrState::Open, PrChecks::Passing, true));
    const MERGED: Option<(PrState, PrChecks, bool)> =
        Some((PrState::Merged, PrChecks::Passing, false));
    const CLOSED: Option<(PrState, PrChecks, bool)> =
        Some((PrState::Closed, PrChecks::Failing, false));

    #[test]
    fn board_shells_have_no_card() {
        let mut shell = changed(pane(AgentState::Working), 1);
        shell.command = vec!["/bin/zsh".into()];
        assert_eq!(Column::of(&shell), None);
    }

    #[test]
    fn board_busy_agents_are_working_whatever_their_pr() {
        for state in [AgentState::Starting, AgentState::Working] {
            assert_eq!(Column::of(&pane(state)), Some(Column::Working));
            let merged = with_pr(pane(state), MERGED);
            assert_eq!(Column::of(&merged), Some(Column::Working));
        }
        let working = with_pr(pane(AgentState::Working), FAILING);
        assert_eq!(Column::of(&working), Some(Column::Working));
        let starting = with_pr(pane(AgentState::Starting), FAILING);
        assert_eq!(Column::of(&starting), Some(Column::NeedsYou));
    }

    #[test]
    fn board_an_agent_that_asks_needs_you_first() {
        let asking = [
            pane(AgentState::Waiting),
            doing(pane(AgentState::Waiting), ActivityKind::Question),
            doing(pane(AgentState::Waiting), ActivityKind::Permission),
        ];
        for info in asking {
            let info = with_pr(changed(info, 1), MERGED);
            assert_eq!(Column::of(&info), Some(Column::NeedsYou));
        }
    }

    #[test]
    fn board_pull_requests_decide_the_column_of_a_quiet_agent() {
        let done = doing(pane(AgentState::Waiting), ActivityKind::TurnDone);
        for info in [done, pane(AgentState::Idle), pane(EXITED)] {
            let of = |status| Column::of(&with_pr(changed(info.clone(), 1), status));
            assert_eq!(of(MERGED), Some(Column::Merged));
            assert_eq!(of(FAILING), Some(Column::NeedsYou));
            assert_eq!(of(WANTS), Some(Column::NeedsYou));
            assert_eq!(of(OPEN), Some(Column::PrOpen));
            assert_eq!(of(None), Some(Column::PrOpen));
            assert_eq!(of(CLOSED), Some(Column::Review));
        }
    }

    #[test]
    fn board_changes_are_ready_to_review() {
        let done = doing(pane(AgentState::Waiting), ActivityKind::TurnDone);
        for info in [done, pane(AgentState::Idle), pane(EXITED)] {
            assert_eq!(Column::of(&changed(info, 2)), Some(Column::Review));
        }
    }

    #[test]
    fn board_a_finished_turn_with_nothing_to_review_needs_you() {
        let done = doing(pane(AgentState::Waiting), ActivityKind::TurnDone);
        assert_eq!(Column::of(&done), Some(Column::NeedsYou));
        assert_eq!(Column::of(&changed(done, 0)), Some(Column::NeedsYou));
    }

    #[test]
    fn board_quiet_agents_with_nothing_to_show_are_left_out() {
        for state in [AgentState::Idle, EXITED] {
            assert_eq!(Column::of(&pane(state)), None);
            assert_eq!(Column::of(&changed(pane(state), 0)), None);
        }
    }

    #[test]
    fn board_layout_needs_room_for_five_columns() {
        let at = |width, height| layout(Rect::new(0, 0, width, height), [1; 5], None);
        assert!(at(119, 20).is_none());
        assert!(at(120, 7).is_none());
        let cards = at(120, 8).unwrap();
        assert_eq!(cards.len(), 5);
        assert_eq!(cards[4], (4, 0, Rect::new(96, 1, 24, 4)));
    }

    #[test]
    fn board_layout_scrolls_the_selected_column_only() {
        // 11 rows between heading and footer: two cards and the "more" row.
        let area = Rect::new(0, 0, 120, 13);
        let cards = layout(area, [5, 5, 0, 0, 0], Some((1, 3))).unwrap();
        let rows: Vec<_> = cards.iter().map(|&(c, row, _)| (c, row)).collect();
        assert_eq!(rows, [(0, 0), (0, 1), (1, 2), (1, 3)]);
    }

    #[test]
    fn board_columns_are_listed_in_order() {
        assert!(Column::ALL.is_sorted());
        assert_eq!(Column::ALL.map(Column::title)[2], "Ready to review");
    }
}
