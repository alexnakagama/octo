//! The order, groups and width of the sidebar.

use std::time::{Duration, Instant};

use octo_protocol::{AgentState, PaneId, PaneInfo};

use super::App;
use super::entry::PaneEntry;
use super::modes::Action;

/// The sidebar's width until the user sets one, and the range it can take.
pub const SIDEBAR_WIDTH: u16 = 30;
pub const SIDEBAR_MIN: u16 = 20;
pub const SIDEBAR_MAX: u16 = 80;

/// Dragging the sidebar's edge to less than this leaves the rail.
const SIDEBAR_SNAP: u16 = 14;
/// Two presses on the sidebar's edge this close together reset its width.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// A sidebar drag in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidebarDrag {
    /// The agent being dragged.
    pub pane: PaneId,
    /// The agent whose place it would take if released now.
    pub over: Option<PaneId>,
}

/// The sidebar's edge being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidebarResize {
    /// The widest this screen allows.
    pub max: u16,
    /// The width before the drag.
    pub start: u16,
}

/// How the sidebar (and `n`/`p`) order the panes of a workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarOrder {
    /// Creation order, in a flat list.
    Created,
    /// Agents that need you first, then working, starting, idle and exited.
    #[default]
    Attention,
}

/// A heading of the sidebar in [`SidebarOrder::Attention`], in the order shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SidebarGroup {
    /// Pinned by the user, whatever the state.
    Pinned,
    /// [`PaneInfo::needs_attention`].
    NeedsYou,
    /// Working or starting.
    Working,
    /// Idle or exited.
    Quiet,
}

impl SidebarGroup {
    pub fn of(info: &PaneInfo) -> Self {
        if info.needs_attention() {
            return SidebarGroup::NeedsYou;
        }
        match info.state {
            AgentState::Waiting => SidebarGroup::NeedsYou,
            AgentState::Working | AgentState::Starting => SidebarGroup::Working,
            AgentState::Idle | AgentState::Exited { .. } => SidebarGroup::Quiet,
        }
    }
}

impl App {
    /// The panes of the current workspace in the order the sidebar shows them.
    pub fn sidebar_order(&self) -> Vec<PaneId> {
        let mut ids: Vec<PaneId> = self.current_panes().map(|p| p.info.id).collect();
        if self.sidebar_order == SidebarOrder::Attention {
            let waiting = self.waiting_by_age();
            let manual = ids.clone();
            let rank = |id: PaneId| {
                let group = self
                    .panes
                    .iter()
                    .find(|p| p.info.id == id)
                    .map(PaneEntry::shown_group);
                // Pins keep the manual order. A pane only held in `NeedsYou`
                // goes after the waiting ones.
                let order = if group == Some(SidebarGroup::Pinned) {
                    &manual
                } else {
                    &waiting
                };
                let at = order.iter().position(|&w| w == id);
                (group, at.unwrap_or(usize::MAX), id)
            };
            ids.sort_by_key(|&id| rank(id));
        }
        ids
    }

    /// [`App::sidebar_order`] split under the headings of the grouped sidebar;
    /// empty groups are left out.
    pub fn sidebar_groups(&self) -> Vec<(SidebarGroup, Vec<PaneId>)> {
        let mut groups: Vec<(SidebarGroup, Vec<PaneId>)> = Vec::new();
        for id in self.sidebar_order() {
            let Some(entry) = self.panes.iter().find(|p| p.info.id == id) else {
                continue;
            };
            let group = entry.shown_group();
            match groups.last_mut() {
                Some((last, ids)) if *last == group => ids.push(id),
                _ => groups.push((group, vec![id])),
            }
        }
        groups
    }

    /// The width to lay the full sidebar out with, `None` for the rail.
    pub fn sidebar_cols(&self) -> Option<u16> {
        self.wide_sidebar.then_some(self.sidebar_width)
    }

    /// Says if saving the width of [`Action::SaveSidebarWidth`] failed.
    pub(crate) fn sidebar_width_saved(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.set_flash(format!("sidebar width not saved: {e}"));
        }
    }

    /// Starts a drag of the edge, or on a second press resets the width.
    pub(crate) fn press_sidebar_edge(&mut self, max: u16, now: Instant) -> Vec<Action> {
        let last = self.sidebar_press.take();
        if last.is_some_and(|at| now.duration_since(at) < DOUBLE_CLICK) {
            let changed = self.sidebar_width != SIDEBAR_WIDTH;
            self.sidebar_width = SIDEBAR_WIDTH;
            self.wide_sidebar = true;
            let save = changed.then_some(Action::SaveSidebarWidth(SIDEBAR_WIDTH));
            return save.into_iter().collect();
        }
        self.sidebar_press = Some(now);
        let start = self.sidebar_width;
        self.sidebar_resize = Some(SidebarResize { max, start });
        Vec::new()
    }

    /// Follows the pointer: the edge goes under it, or snaps to the rail.
    pub(super) fn drag_sidebar_edge(&mut self, resize: SidebarResize, column: u16) {
        let width = column.saturating_add(1);
        self.wide_sidebar = width >= SIDEBAR_SNAP;
        if self.wide_sidebar {
            self.sidebar_width = width.clamp(SIDEBAR_MIN, resize.max);
        }
    }

    /// Ends the drag and returns the width to save, if it changed. Ending on
    /// the rail keeps the width from before, for the sidebar to come back to.
    pub(super) fn end_sidebar_resize(&mut self) -> Option<u16> {
        let resize = self.sidebar_resize.take()?;
        if !self.wide_sidebar {
            self.sidebar_width = resize.start;
        }
        (self.sidebar_width != resize.start).then_some(self.sidebar_width)
    }
}
