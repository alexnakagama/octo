//! An agent as the UI keeps it, and the pulse of a state change.

use octo_protocol::{AgentState, PaneInfo, Size};

use super::sidebar::SidebarGroup;
use crate::board::Column;
use crate::mirror::PaneMirror;

/// How old a pane's state must be before its row leaves its sidebar group.
pub(super) const GROUP_HOLD_MS: u64 = 3_000;

/// Programs that run what is pasted into them, so a review gets no Enter.
const SHELLS: [&str; 5] = ["sh", "bash", "zsh", "fish", "dash"];

pub(crate) fn is_shell(info: &PaneInfo) -> bool {
    info.command
        .first()
        .and_then(|c| c.rsplit('/').next())
        .is_some_and(|name| SHELLS.contains(&name))
}

/// A shell no agent was started in by hand: such an agent's hooks report what
/// it does and its usage.
pub(super) fn is_plain_shell(info: &PaneInfo) -> bool {
    is_shell(info) && info.activity.is_none() && info.usage.is_none()
}

/// How long a state change glows, in ticks of [`App::frame`].
pub const PULSE_FRAMES: usize = 12;

/// What a state change is announced as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PulseKind {
    Waiting,
    Done,
    Failed,
}

/// A state change that is still glowing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pulse {
    pub kind: PulseKind,
    /// The frame it started on.
    pub start: usize,
}

pub(super) fn pulse_for(old: AgentState, new: AgentState) -> Option<PulseKind> {
    if old == new {
        return None;
    }
    match new {
        AgentState::Waiting => Some(PulseKind::Waiting),
        AgentState::Idle if matches!(old, AgentState::Working | AgentState::Starting) => {
            Some(PulseKind::Done)
        }
        AgentState::Exited {
            code: None | Some(0),
        } => Some(PulseKind::Done),
        AgentState::Exited { .. } => Some(PulseKind::Failed),
        _ => None,
    }
}

pub struct PaneEntry {
    pub info: PaneInfo,
    pub pulse: Option<Pulse>,
    pub mirror: PaneMirror,
    /// The group the sidebar shows the pane in; it may lag behind `info`.
    pub group: SidebarGroup,
    /// The board column of the pane's card; it lags the same way.
    pub column: Option<Column>,
}

impl PaneEntry {
    pub(super) fn new(info: PaneInfo, size: Size) -> Self {
        PaneEntry {
            group: SidebarGroup::of(&info),
            column: Column::of(&info),
            info,
            pulse: None,
            mirror: PaneMirror::new(size),
        }
    }

    /// The heading the grouped sidebar lists the pane under.
    pub fn shown_group(&self) -> SidebarGroup {
        if self.info.pinned {
            SidebarGroup::Pinned
        } else {
            self.group
        }
    }

    /// The pulse at `frame` and how strong it still is, fading from 0.35.
    pub fn pulse_amount(&self, frame: usize) -> Option<(PulseKind, f32)> {
        let pulse = self.pulse?;
        let elapsed = frame.wrapping_sub(pulse.start);
        (elapsed < PULSE_FRAMES).then(|| {
            let left = 1.0 - elapsed as f32 / PULSE_FRAMES as f32;
            (pulse.kind, 0.35 * left)
        })
    }

    /// Moves the pane to the group and board column of its state: at once if
    /// it needs the user, otherwise once that state has held, so that short
    /// bursts move no rows.
    pub(super) fn settle(&mut self, now_ms: u64) {
        let group = SidebarGroup::of(&self.info);
        let column = Column::of(&self.info);
        let held = now_ms.saturating_sub(self.info.state_since) >= GROUP_HOLD_MS;
        if held || group == SidebarGroup::NeedsYou {
            self.group = group;
        }
        if held || column == Some(Column::NeedsYou) {
            self.column = column;
        }
    }
}
