//! Focus, splits, sizes and workspaces.

use octo_protocol::{ActivityKind, AgentState, ClientMsg, PaneId, PaneSize, Size, WorkspaceId};
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::modes::{Action, Mode, PromptFor, SplitChoice};
use super::{App, View};
use crate::split::{Dir, Side, Splits};

/// Percent a split grows or shrinks per Shift+arrow.
const RESIZE_STEP: u16 = 5;

impl App {
    /// The focused pane's position among [`App::current_panes`].
    pub fn focused_index(&self) -> Option<usize> {
        let id = self.focused?;
        self.current_panes().position(|p| p.info.id == id)
    }

    pub(super) fn workspace_of(&self, pane: PaneId) -> Option<WorkspaceId> {
        self.panes
            .iter()
            .find(|p| p.info.id == pane)
            .map(|p| p.info.workspace)
    }

    /// Shows workspace `id`, restoring the focus and zoom it had when left.
    pub fn switch_workspace(&mut self, id: WorkspaceId) {
        if id == self.current || !self.workspaces.iter().any(|w| w.id == id) {
            return;
        }
        if self.mode == Mode::Scroll {
            let leave = self.leave_scroll();
            self.queued.extend(leave);
        }
        if self.reviewed_pane().is_some() {
            self.leave_review();
        }
        let view = View {
            focused: self.focused,
            zoomed: self.zoomed,
            splits: self.splits.take(),
        };
        self.views.insert(self.current, view);
        self.load_view(id);
    }

    /// Makes `id` the current workspace with its remembered focus, zoom and
    /// splits; a workspace seen for the first time shows its first pane.
    pub(super) fn load_view(&mut self, id: WorkspaceId) {
        self.current = id;
        let view = self.views.remove(&id).unwrap_or_default();
        self.zoomed = view.zoomed;
        let saved = view
            .splits
            .filter(|t| t.leaves().iter().all(|&p| self.workspace_of(p) == Some(id)));
        self.splits = saved.or_else(|| self.current_panes().next().map(|p| Splits::new(p.info.id)));
        self.focused = self.splits.as_ref().and_then(|t| {
            view.focused
                .filter(|&f| t.contains(f))
                .or_else(|| t.leaves().first().copied())
        });
    }

    /// Puts `id` on screen and focuses it, switching to its workspace first
    /// when it is elsewhere. A pane that is already in a split is just
    /// focused; any other replaces the focused one, which keeps running.
    pub fn show(&mut self, id: PaneId) {
        if let Some(ws) = self.workspace_of(id) {
            self.switch_workspace(ws);
        }
        if self.reviewed_pane().is_some_and(|pane| pane != id) {
            self.leave_review();
        }
        if self.mode == Mode::Scroll && self.focused != Some(id) {
            let leave = self.leave_scroll();
            self.queued.extend(leave);
        }
        let placed = match (self.splits.as_mut(), self.focused) {
            (Some(tree), _) if tree.contains(id) => true,
            (Some(tree), Some(at)) => tree.replace(at, id),
            _ => false,
        };
        if !placed {
            self.splits = Some(Splits::new(id));
        }
        self.focused = Some(id);
    }

    /// Like [`App::show`], but a pane that isn't on screen gets a new split of
    /// `at` instead of replacing the focused leaf. Falls back to `show` when
    /// `at` is no longer on screen.
    pub(super) fn show_split(&mut self, id: PaneId, at: PaneId, dir: Dir) {
        if self.workspace_of(id).is_some_and(|ws| ws == self.current)
            && let Some(tree) = self.splits.as_mut()
            && !tree.contains(id)
            && tree.split(at, dir, id)
        {
            self.zoomed = false;
        }
        self.show(id);
    }

    /// The rows of the split picker: this workspace's agents that are not on
    /// screen, then one new agent per profile.
    pub fn split_choices(&self) -> Vec<SplitChoice> {
        let shown = self.splits.as_ref().map(Splits::leaves).unwrap_or_default();
        let hidden = self
            .panes
            .iter()
            .filter(|p| p.info.workspace == self.current && !shown.contains(&p.info.id))
            .map(|p| SplitChoice::Pane(p.info.id));
        hidden
            .chain((0..self.profiles.len()).map(SplitChoice::New))
            .collect()
    }

    /// Records the sizes wanted for new panes (`default`) and for the visible
    /// ones; returns a resize request carrying only what changed.
    pub fn set_sizes(&mut self, default: Size, sizes: Vec<PaneSize>) -> Option<Action> {
        let changed: Vec<PaneSize> = sizes
            .into_iter()
            .filter(|s| self.sent_sizes.get(&s.pane) != Some(&s.size))
            .collect();
        if changed.is_empty() && self.sent_default == Some(default) {
            return None;
        }
        self.sent_default = Some(default);
        // The frozen screen no longer fits a resized pane.
        if self
            .selection
            .as_ref()
            .is_some_and(|sel| changed.iter().any(|s| s.pane == sel.pane()))
        {
            self.selection = None;
        }
        for s in &changed {
            self.sent_sizes.insert(s.pane, s.size);
        }
        Some(Action::Send(ClientMsg::Resize {
            default,
            panes: changed,
        }))
    }

    /// The size pane `id` was last asked to be; `None` before it was drawn.
    pub fn sent_size(&self, id: PaneId) -> Option<Size> {
        self.sent_sizes.get(&id).copied()
    }

    /// The size the focused pane was last asked to be.
    pub(super) fn focused_size(&self) -> Size {
        self.focused
            .and_then(|id| self.sent_sizes.get(&id).copied())
            .or(self.sent_default)
            .unwrap_or(Size::DEFAULT)
    }

    /// Shows an agent we spawned, in the split the picker asked for if any.
    pub(super) fn show_new(&mut self, id: PaneId) {
        match self.pending_split.take() {
            Some((at, dir)) => self.show_split(id, at, dir),
            None => self.show(id),
        }
    }

    pub(super) fn split_count(&self) -> usize {
        self.splits.as_ref().map_or(0, |t| t.leaves().len())
    }

    /// Focuses the split next to the focused one, if there is one.
    pub(super) fn focus_side(&mut self, side: Side) {
        let next = self
            .focused
            .zip(self.splits.as_ref())
            .and_then(|(f, tree)| tree.neighbour(f, side));
        if let Some(id) = next {
            self.show(id);
        }
    }

    pub(super) fn resize_focused(&mut self, side: Side) {
        if let (Some(f), Some(tree)) = (self.focused, self.splits.as_mut()) {
            tree.resize(f, side, RESIZE_STEP);
        }
    }

    /// Removes the focused split; its agent keeps running.
    pub(super) fn unsplit(&mut self) {
        if self.split_count() < 2 {
            self.set_flash("no split to remove");
            return;
        }
        let (Some(f), Some(tree)) = (self.focused, self.splits.take()) else {
            return;
        };
        let (rest, sibling) = tree.remove(f);
        self.splits = rest;
        match sibling {
            Some(id) => self.show(id),
            None => self.focused = None,
        }
    }

    pub(super) fn focus_offset(&mut self, delta: isize) {
        let ids = self.sidebar_order();
        if ids.is_empty() {
            return;
        }
        let cur = self
            .focused
            .and_then(|f| ids.iter().position(|&id| id == f))
            .unwrap_or(0);
        let next = (cur as isize + delta).rem_euclid(ids.len() as isize) as usize;
        self.show(ids[next]);
    }

    /// Panes that need attention: permission prompts, then other waiting agents,
    /// then pull requests in trouble; longest in its state first (ties by id).
    pub(super) fn waiting_by_age(&self) -> Vec<PaneId> {
        let mut v: Vec<_> = self
            .panes
            .iter()
            .filter(|p| p.info.needs_attention())
            .map(|p| {
                let permission = p
                    .info
                    .activity
                    .as_ref()
                    .is_some_and(|a| a.kind == octo_protocol::ActivityKind::Permission);
                let class = match p.info.state {
                    AgentState::Waiting if permission => 0,
                    AgentState::Waiting => 1,
                    _ => 2,
                };
                (class, p.info.state_since, p.info.id)
            })
            .collect();
        v.sort();
        v.into_iter().map(|(_, _, id)| id).collect()
    }

    /// Focuses the longest-waiting pane; from a waiting pane, the next one in that order.
    pub(super) fn focus_next_waiting(&mut self) {
        let list = self.waiting_by_age();
        if list.is_empty() {
            self.set_flash("no agent is waiting");
            return;
        }
        let next = self
            .focused
            .and_then(|f| list.iter().position(|&id| id == f))
            .map_or(0, |i| (i + 1) % list.len());
        self.show(list[next]);
    }

    /// Shows a workspace we just created and asks what to call it.
    pub(super) fn open_new_workspace(&mut self, id: WorkspaceId) {
        self.switch_workspace(id);
        self.input.clear();
        self.mode = Mode::Prompt(PromptFor::Rename(id));
    }

    /// Switches `delta` workspaces along the list, wrapping.
    pub(super) fn workspace_offset(&mut self, delta: isize) {
        let len = self.workspaces.len() as isize;
        let Some(at) = self.workspaces.iter().position(|w| w.id == self.current) else {
            return;
        };
        let next = (at as isize + delta).rem_euclid(len.max(1)) as usize;
        if let Some(id) = self.workspaces.get(next).map(|w| w.id) {
            self.switch_workspace(id);
        }
    }

    /// Tells the daemon which finished turns the user has seen, after input
    /// that may have moved the focus from `before`: that of the pane they went
    /// to, and of the one they were looking at.
    pub fn seen_since(&self, before: Option<PaneId>) -> Vec<Action> {
        if self.focused == before {
            return Vec::new();
        }
        [before, self.focused]
            .into_iter()
            .flatten()
            .filter(|&id| {
                self.panes.iter().any(|p| {
                    p.info.id == id
                        && p.info.state == AgentState::Waiting
                        && p.info
                            .activity
                            .as_ref()
                            .is_some_and(|a| a.kind == ActivityKind::TurnDone)
                })
            })
            .map(|pane| Action::Send(ClientMsg::Seen { pane }))
            .collect()
    }

    /// Opens the split picker for the focused pane.
    pub(crate) fn open_split_pick(&mut self, dir: Dir) {
        if self.focused.is_some() {
            self.mode = Mode::SplitPick { dir, selected: 0 };
        }
    }

    pub(super) fn on_key_split_pick(
        &mut self,
        key: KeyEvent,
        dir: Dir,
        selected: usize,
    ) -> Vec<Action> {
        let len = self.split_choices().len();
        let set = |app: &mut App, selected: usize| {
            app.mode = Mode::SplitPick { dir, selected };
        };
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => set(self, (selected + len - 1) % len.max(1)),
            KeyCode::Down | KeyCode::Char('j') => set(self, (selected + 1) % len.max(1)),
            KeyCode::Enter => self.choose_split(dir, selected),
            KeyCode::Char(d @ '1'..='9') => self.choose_split(dir, usize::from(d as u8 - b'1')),
            KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    fn choose_split(&mut self, dir: Dir, index: usize) {
        self.mode = Mode::Normal;
        let (Some(at), Some(choice)) = (self.focused, self.split_choices().get(index).copied())
        else {
            return;
        };
        match choice {
            SplitChoice::Pane(id) => self.show_split(id, at, dir),
            SplitChoice::New(profile) => self.open_spawn(profile, Some((at, dir))),
        }
    }
}
