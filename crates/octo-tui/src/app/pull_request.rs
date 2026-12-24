//! Opening a pull request and following up on it.

use octo_protocol::{ClientMsg, PaneId, PrChecks, PrFeedback, PrState};
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::App;
use super::modes::{Action, Mode, Pending, PrPreview};
use crate::review;

impl App {
    /// Shows the feedback we asked for, unless the user has since moved on.
    pub(super) fn open_pr_preview(&mut self, pane: PaneId, feedback: &PrFeedback) {
        if feedback.failures.is_empty() && feedback.reviews.is_empty() {
            self.set_flash("no failed check or review comment to send");
            return;
        }
        if self.mode != Mode::Normal || self.focused != Some(pane) {
            return;
        }
        let Some(pr) = self.focused_entry().and_then(|e| e.info.pr.as_ref()) else {
            return;
        };
        self.pr_preview = Some(PrPreview {
            pane,
            number: pr.number,
            text: review::pr_prompt(pr, feedback),
            scroll: 0,
        });
        self.mode = Mode::PrPreview;
    }

    pub(super) fn scroll_pr_preview(&mut self, delta: isize) {
        let (cols, rows) = self.preview_size;
        if let Some(preview) = &mut self.pr_preview {
            let last = review::wrap(&preview.text, cols.into())
                .len()
                .saturating_sub(rows.into());
            preview.scroll = preview
                .scroll
                .min(last)
                .saturating_add_signed(delta)
                .min(last);
        }
    }

    pub(super) fn on_key_pr_preview(&mut self, key: KeyEvent) -> Vec<Action> {
        let page = isize::try_from(self.preview_size.1.max(1)).unwrap_or(1);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.leave_review(),
            KeyCode::Enter => return self.send_pr_preview(),
            KeyCode::Down | KeyCode::Char('j') => self.scroll_pr_preview(1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_pr_preview(-1),
            KeyCode::PageDown => self.scroll_pr_preview(page),
            KeyCode::PageUp => self.scroll_pr_preview(-page),
            KeyCode::Home | KeyCode::Char('g') => self.scroll_pr_preview(isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.scroll_pr_preview(isize::MAX),
            _ => {}
        }
        Vec::new()
    }

    /// Pastes the previewed text into its agent. A refusal keeps the preview.
    fn send_pr_preview(&mut self) -> Vec<Action> {
        let Some(preview) = self.pr_preview.take() else {
            return Vec::new();
        };
        let Some(paste) = self.paste_to_agent(preview.pane, &preview.text, "PR feedback") else {
            self.pr_preview = Some(preview);
            return Vec::new();
        };
        if !self.awaits_enter(preview.pane) {
            self.set_flash("PR feedback pasted, press Enter to send");
        }
        self.leave_review();
        vec![paste]
    }

    /// Acts on the focused pane's pull request: fetches what is wrong with it,
    /// offers to clean up after a merge, or else says where it stands.
    pub(super) fn follow_up_pr(&mut self) -> Vec<Action> {
        let Some(entry) = self.focused_entry() else {
            return Vec::new();
        };
        let pane = entry.info.id;
        let status = entry.info.pr_status;
        let Some(number) = entry.info.pr.as_ref().map(|pr| pr.number) else {
            self.set_flash("this agent has no pull request");
            return Vec::new();
        };
        if status.and_then(|s| s.trouble()).is_some() {
            self.set_flash("fetching PR feedback…");
            return vec![Action::Send(ClientMsg::PrFeedback { pane })];
        }
        if status.is_some_and(|s| s.state == PrState::Merged) {
            self.mode = Mode::Confirm(Pending::CleanUpPr(pane));
            return Vec::new();
        }
        let state = match status {
            None => "status not known yet",
            Some(s) => match (s.state, s.checks) {
                // Handled above.
                (PrState::Merged, _) => "merged",
                (PrState::Closed, _) => "closed",
                (PrState::Open, PrChecks::Pending) => "checks pending",
                (PrState::Open, _) if s.approved => "approved",
                (PrState::Open, PrChecks::Passing) => "checks passing",
                (PrState::Open, _) => "open",
            },
        };
        self.set_flash(format!("PR #{number}: {state}"));
        Vec::new()
    }

    /// Pushes `pane`'s worktree. A title opens a new pull request.
    pub(super) fn open_pr(&mut self, pane: PaneId, title: Option<String>) -> Action {
        self.set_flash("pushing…");
        Action::Send(ClientMsg::OpenPr { pane, title })
    }
}
