//! Reviewing a worktree: keys, comments, viewed marks and conflicts.

use std::time::{Duration, Instant};

use octo_protocol::{ActivityKind, ClientMsg, PaneId, PaneInfo};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;

use super::App;
use super::diff_view::{DiffSplit, DiffView, SPLIT_FROM, marked};
use super::entry::is_shell;
use super::modes::{Action, Mode, Pending, PromptFor};
use crate::{highlight, review};

/// How long after a pasted review or a reply its Enter goes, so the program
/// doesn't take it as part of a paste. Codex needs more than 100 ms.
pub(super) const ENTER_DELAY: Duration = Duration::from_millis(250);

/// Why a review can't be typed into this pane now.
fn refuses_review(info: &PaneInfo) -> Option<&'static str> {
    if info.state.is_exited() {
        return Some("the agent has exited");
    }
    // Enter would answer the prompt, possibly approving it.
    let asking = info.state.needs_attention()
        && info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::Permission);
    asking.then_some("the agent is asking for permission")
}

impl App {
    /// Sends the Enters that pasted text is waiting for, once they are due.
    pub(super) fn submit_review(&mut self) {
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending_enter)
            .into_iter()
            .partition(|(_, at, _)| at.elapsed() >= ENTER_DELAY);
        self.pending_enter = waiting;
        for (pane, _, what) in due {
            let refusal = match self.panes.iter().find(|p| p.info.id == pane) {
                Some(entry) => refuses_review(&entry.info),
                None => Some("the pane is gone"),
            };
            match refusal {
                Some(why) => self.set_flash(format!("{what} not submitted: {why}")),
                None => self.queued.push(Action::Send(ClientMsg::Input {
                    pane,
                    data: b"\r".to_vec(),
                })),
            }
        }
    }

    /// Pastes the diff's comments into its agent and leaves the review. A
    /// refusal keeps both.
    fn send_review(&mut self) -> Vec<Action> {
        let Some(pane) = self.diff.as_ref().map(|d| d.pane) else {
            return Vec::new();
        };
        let drafts = self.drafts.get(&pane).filter(|d| !d.is_empty());
        let Some(drafts) = drafts else {
            self.set_flash("no comments to send");
            return Vec::new();
        };
        let prompt = review::format_prompt(drafts);
        let Some(paste) = self.paste_to_agent(pane, &prompt, "review") else {
            return Vec::new();
        };
        // Only a shell is left without an Enter on the way.
        if !self.awaits_enter(pane) {
            self.set_flash("review pasted, press Enter to send");
        }
        self.drafts.remove(&pane);
        self.leave_review();
        vec![paste]
    }

    /// Pastes `text` into a pane's agent; the Enter follows from
    /// [`Self::tick`], except into a shell. `what` names the text if the Enter
    /// is refused. None after flashing a refusal.
    pub(super) fn paste_to_agent(
        &mut self,
        pane: PaneId,
        text: &str,
        what: &'static str,
    ) -> Option<Action> {
        let Some(entry) = self.panes.iter().find(|p| p.info.id == pane) else {
            self.set_flash("can't send: the pane is gone");
            return None;
        };
        if let Some(why) = refuses_review(&entry.info) {
            self.set_flash(format!("can't send: {why}"));
            return None;
        }
        // Without it, every line of the text would be submitted on its own.
        if !entry.mirror.screen().bracketed_paste() {
            self.set_flash("can't send: the program doesn't accept pasted text");
            return None;
        }
        if !is_shell(&entry.info) {
            self.pending_enter.retain(|(to, ..)| *to != pane);
            self.pending_enter.push((pane, Instant::now(), what));
        }
        let data = format!("\x1b[200~{text}\x1b[201~").into_bytes();
        Some(Action::Send(ClientMsg::Input { pane, data }))
    }

    pub(super) fn awaits_enter(&self, pane: PaneId) -> bool {
        self.pending_enter.iter().any(|(to, ..)| *to == pane)
    }

    /// Shows a diff we asked for, unless the user has since moved on. A newer
    /// diff of the one on screen keeps the cursor where it was.
    pub(super) fn open_diff(&mut self, pane: PaneId, text: &str, truncated: bool) {
        let shown = self.diff.as_ref().filter(|d| d.pane == pane);
        let wanted = match self.mode {
            Mode::Normal => true,
            Mode::Diff => shown.is_some(),
            _ => false,
        };
        if !wanted || self.focused != Some(pane) {
            return;
        }
        let at = shown.map(|d| (d.cursor, d.offset, d.split));
        let lines = text.lines().map(str::to_owned).collect();
        let mut diff = DiffView::new(pane, lines, truncated);
        if self.diff_highlight {
            diff.tokens = highlight::highlight(&diff.parsed, &diff.lines);
        }
        let size = self.focused_size();
        let page = usize::from(size.rows.max(1));
        diff.split = match (at, self.diff_split) {
            (Some((_, _, split)), _) => split,
            (None, DiffSplit::On) => true,
            (None, DiffSplit::Off) => false,
            (None, DiffSplit::Auto) => {
                let tile = Rect::new(0, 0, size.cols, size.rows);
                crate::view::diff_areas(self, &diff, tile).1.width >= SPLIT_FROM
            }
        };
        diff.visible = diff.shown_rows();
        // A mark is only good for the changes it was made on.
        if let Some(marks) = self.viewed.get_mut(&pane) {
            marks.retain(|path, print| {
                let mut files = diff.parsed.files.iter();
                files.any(|f| f.path == *path && f.fingerprint == *print)
            });
            diff.set_viewed(marked(marks, &diff.parsed), page);
        }
        if let Some((cursor, offset, _)) = at {
            diff.offset = offset;
            diff.move_to(cursor, page);
        }
        if let Some(drafts) = self.drafts.get_mut(&pane) {
            review::reanchor(drafts, &diff.parsed, &diff.lines);
        }
        self.diff = Some(diff);
        self.mode = Mode::Diff;
    }

    /// The pane the diff view, a dialog or the confirmation prompt is about.
    pub(super) fn reviewed_pane(&self) -> Option<PaneId> {
        match self.mode {
            Mode::Diff | Mode::Prompt(PromptFor::Comment) => self.diff.as_ref().map(|d| d.pane),
            Mode::Prompt(PromptFor::PullRequest(pane)) => Some(pane),
            Mode::Confirm(pending) => pending.pane(),
            Mode::PrPreview => self.pr_preview.as_ref().map(|p| p.pane),
            Mode::CatchUp => self.catch_up.as_ref().map(|c| c.pane),
            _ => None,
        }
    }

    pub(super) fn leave_review(&mut self) {
        self.mode = Mode::Normal;
        self.diff = None;
        self.pr_preview = None;
        self.catch_up = None;
    }

    /// The comment `c` edits and `x` deletes: the last one ending on the
    /// cursor's row. An outdated one can only be deleted.
    pub(super) fn comment_at_cursor(&self, outdated_too: bool) -> Option<usize> {
        let diff = self.diff.as_ref()?;
        self.drafts.get(&diff.pane)?.iter().rposition(|c| {
            diff.representative(c.rows.1) == diff.cursor && (outdated_too || !c.outdated)
        })
    }

    /// The comment a new text would replace; a range always adds one.
    fn edited_comment(&self) -> Option<usize> {
        self.diff.as_ref().filter(|d| d.anchor.is_none())?;
        self.comment_at_cursor(false)
    }

    /// Whether the cursor's row belongs to a file; says so otherwise.
    fn cursor_in_file(&mut self) -> bool {
        let in_file = self
            .diff
            .as_ref()
            .and_then(|d| d.parsed.rows.get(d.cursor))
            .is_some_and(|r| r.file.is_some());
        if !in_file {
            self.set_flash("there is no file here to comment on");
        }
        in_file
    }

    /// Marks the cursor's file as viewed and moves on to the next one that
    /// isn't, or takes the mark back.
    fn toggle_viewed(&mut self) {
        let page = usize::from(self.focused_size().rows.max(1));
        let Some(diff) = self.diff.as_mut() else {
            return;
        };
        diff.anchor = None;
        let index = diff.parsed.rows.get(diff.cursor).and_then(|r| r.file);
        let Some((index, file)) = index.and_then(|i| Some((i, diff.parsed.files.get(i)?))) else {
            self.set_flash("there is no file here");
            return;
        };
        let marks = self.viewed.entry(diff.pane).or_default();
        let was_viewed = diff.viewed.get(index) == Some(&true);
        if was_viewed {
            marks.remove(&file.path);
        } else {
            marks.insert(file.path.clone(), file.fingerprint);
        }
        let viewed = marked(marks, &diff.parsed);
        let next = (index + 1..viewed.len())
            .find(|&i| !was_viewed && viewed.get(i) == Some(&false))
            .and_then(|i| diff.parsed.files.get(i))
            .map(|f| f.first_row);
        diff.set_viewed(viewed, page);
        if let Some(row) = next {
            diff.move_to(row, page);
        }
    }

    /// Puts the cursor on the header of file `index` of the diff.
    pub(super) fn jump_to_file(&mut self, index: usize) {
        let page = usize::from(self.focused_size().rows.max(1));
        let Some(diff) = self.diff.as_mut() else {
            return;
        };
        if let Some(row) = diff.parsed.files.get(index).map(|f| f.first_row) {
            diff.anchor = None;
            diff.move_to(row, page);
        }
    }

    fn prompt_comment(&mut self) {
        let text = self.edited_comment().and_then(|i| {
            let pane = self.diff.as_ref()?.pane;
            Some(self.drafts.get(&pane)?.get(i)?.text.clone())
        });
        if text.is_none() && !self.cursor_in_file() {
            return;
        }
        self.input = text.unwrap_or_default();
        self.mode = Mode::Prompt(PromptFor::Comment);
    }

    pub(super) fn save_comment(&mut self, text: &str) {
        let edited = self.edited_comment();
        let Some(diff) = self.diff.as_mut() else {
            return;
        };
        let rows = diff.selected_rows();
        diff.anchor = None;
        if text.is_empty() {
            return;
        }
        let drafts = self.drafts.entry(diff.pane).or_default();
        if let Some(old) = edited.and_then(|i| drafts.get_mut(i)) {
            old.text = text.to_owned();
        } else if let Some(new) = review::comment(&diff.parsed, &diff.lines, rows, text.to_owned())
        {
            drafts.push(new);
        }
    }

    fn delete_comment(&mut self) {
        let Some(at) = self.comment_at_cursor(true) else {
            self.cursor_in_file();
            return;
        };
        if let Some(diff) = &self.diff
            && let Some(drafts) = self.drafts.get_mut(&diff.pane)
        {
            drafts.remove(at);
        }
    }

    pub(super) fn on_key_diff(&mut self, key: KeyEvent) -> Vec<Action> {
        match key.code {
            KeyCode::Char('c') => {
                self.prompt_comment();
                return Vec::new();
            }
            KeyCode::Char('x') => {
                self.delete_comment();
                return Vec::new();
            }
            KeyCode::Char('v') => {
                self.toggle_viewed();
                return Vec::new();
            }
            KeyCode::Char('f') => {
                self.diff_files = !self.diff_files;
                return Vec::new();
            }
            KeyCode::Char('s') => return self.send_review(),
            KeyCode::Char('R') => {
                return self
                    .diff
                    .iter()
                    .map(|d| Action::Send(ClientMsg::Diff { pane: d.pane }))
                    .collect();
            }
            _ => {}
        }
        let page = self.focused_size().rows.max(1);
        let page = usize::from(page);
        let Some(diff) = self.diff.as_mut() else {
            self.leave_review();
            return Vec::new();
        };
        let rows = isize::try_from(page).unwrap_or(isize::MAX);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => diff.move_by(-1, page),
            KeyCode::Down | KeyCode::Char('j') => diff.move_by(1, page),
            KeyCode::PageUp => diff.move_by(-rows, page),
            KeyCode::PageDown => diff.move_by(rows, page),
            KeyCode::Char('w') => diff.set_split(!diff.split, page),
            KeyCode::Char('g') => diff.move_to(0, page),
            KeyCode::Char('G') => {
                diff.move_to(diff.visible.last().copied().unwrap_or(0), page);
            }
            KeyCode::Char(c @ (']' | '[')) => {
                if let Some(row) = diff.file_row(c == ']') {
                    diff.move_to(row, page);
                }
            }
            _ => {}
        }
        match key.code {
            // There is nothing under a folded header to take a range of.
            KeyCode::Char(' ') if diff.anchor.is_none() && diff.is_fold(diff.cursor) => {}
            KeyCode::Char(' ') => {
                diff.anchor = match diff.anchor {
                    Some(_) => None,
                    None => Some(diff.cursor),
                };
            }
            KeyCode::Char('m') => self.mode = Mode::Confirm(Pending::Merge(diff.pane)),
            KeyCode::Esc if diff.anchor.is_some() => diff.anchor = None,
            KeyCode::Esc | KeyCode::Char('q') => self.leave_review(),
            _ => {}
        }
        Vec::new()
    }

    /// Asks to confirm `pending` if nothing else is going on in its agent's
    /// pane; otherwise, and for a shell, only names the conflicted files.
    pub(super) fn offer(&mut self, pending: Pending, pane: PaneId, files: &[String], what: &str) {
        let agent = self
            .panes
            .iter()
            .any(|p| p.info.id == pane && !is_shell(&p.info));
        if agent && self.mode == Mode::Normal && self.focused == Some(pane) {
            self.mode = Mode::Confirm(pending);
        } else {
            self.set_flash(format!("{what} conflict in {}", files.join(", ")));
        }
    }

    /// Pastes the prompt about a pane's conflicts into its agent.
    pub(super) fn send_conflicts(&mut self, pane: PaneId) -> Option<Action> {
        let entry = self.panes.iter().find(|p| p.info.id == pane)?;
        let base = entry.info.base.as_ref();
        let Some(base) = base.filter(|b| !b.conflicts.is_empty()) else {
            self.set_flash("no conflicts left");
            return None;
        };
        let prompt = review::conflict_prompt(&base.branch, &base.conflicts);
        self.paste_to_agent(pane, &prompt, "conflict prompt")
    }

    /// The focused pane, if it has a worktree to review; says so otherwise.
    pub(super) fn focused_worktree(&mut self) -> Option<PaneId> {
        let entry = self.focused_entry()?;
        let pane = entry.info.branch.is_some().then_some(entry.info.id);
        if pane.is_none() {
            self.set_flash("this agent has no worktree");
        }
        pane
    }
}
