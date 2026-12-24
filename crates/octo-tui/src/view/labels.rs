//! Glyphs, colors and labels of an agent, shared by several views.

use std::collections::HashSet;

use octo_protocol::{ActivityKind, AgentState, PaneInfo, PrChecks, PrState, PrTrouble};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use crate::age::age_label;
use crate::app::{App, PaneEntry};
use crate::theme::Theme;

pub(super) const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn state_glyph(state: AgentState, frame: usize, theme: &Theme) -> (&'static str, Color) {
    match state {
        AgentState::Starting => ("◌", theme.starting),
        AgentState::Working => (SPINNER[frame % SPINNER.len()], theme.working),
        AgentState::Waiting => ("●", theme.waiting),
        AgentState::Idle => ("○", theme.idle),
        AgentState::Exited { code: Some(0) } => ("✓", theme.ok),
        AgentState::Exited { .. } => ("✗", theme.error),
    }
}

/// An agent's glyph in the sidebar and on the board: [`state_glyph`], but one
/// that needs the user shows why. An unknown reason keeps the plain ball.
pub(super) fn sidebar_glyph(app: &App, info: &PaneInfo) -> (&'static str, Color) {
    let theme = app.theme();
    if info.state == AgentState::Waiting {
        match info.activity.as_ref().map(|a| a.kind) {
            Some(ActivityKind::Permission) => return ("!", theme.waiting),
            Some(ActivityKind::Question) => return ("?", theme.waiting),
            _ => {}
        }
    } else if info.needs_attention() {
        // Not waiting, so its pull request is in trouble.
        return ("⇡", pr_color(info, &theme));
    }
    state_glyph(info.state, app.frame, &theme)
}

/// How a pane that just changed state is lit: a fading background, or, in a
/// theme whose colors can't be blended, a blink for its glyph.
pub(super) fn pulse_style(app: &App, entry: &PaneEntry) -> Style {
    let (Some((kind, amount)), Some(pulse)) = (entry.pulse_amount(app.frame), entry.pulse) else {
        return Style::default();
    };
    let theme = app.theme();
    match theme.tint(theme.pulse_color(kind), amount) {
        Some(bg) => Style::default().bg(bg),
        None if (app.frame.wrapping_sub(pulse.start) / 3).is_multiple_of(2) => {
            Style::default().add_modifier(Modifier::REVERSED)
        }
        None => Style::default(),
    }
}

/// The part of [`pulse_style`] that goes on the state glyph alone.
pub(super) fn glyph_pulse(app: &App, entry: &PaneEntry) -> Style {
    Style {
        bg: None,
        ..pulse_style(app, entry)
    }
}

/// The icon of the pane's agent profile and the space after it.
pub(super) fn profile_icon(app: &App, info: &PaneInfo) -> Option<Span<'static>> {
    let (glyph, color) = app.icons.for_profile(&info.profile, &app.theme())?;
    Some(Span::styled(
        format!("{glyph} "),
        Style::default().fg(color),
    ))
}

/// The pane's pull request as `#7` plus a mark for where it stands: `…` checks
/// pending, `✓` passing, `✗` failing, `±` changes requested, `merged`, `closed`.
pub fn pr_label(info: &PaneInfo) -> Option<String> {
    let number = info.pr.as_ref()?.number;
    let mark = match info.pr_status {
        None => "",
        Some(s) => match s.state {
            PrState::Merged => " merged",
            PrState::Closed => " closed",
            // Failed checks come first, as in `PrStatus::trouble`.
            PrState::Open if s.checks == PrChecks::Failing => "✗",
            PrState::Open if s.changes_requested => "±",
            PrState::Open => match s.checks {
                PrChecks::Pending => "…",
                PrChecks::Passing => "✓",
                PrChecks::None | PrChecks::Failing => "",
            },
        },
    };
    Some(format!("#{number}{mark}"))
}

/// The pane's pull request, else the issue it was started on, as `#7`.
pub(super) fn pr_or_issue_label(info: &PaneInfo) -> Option<String> {
    pr_label(info).or_else(|| info.issue.map(|n| format!("#{n}")))
}

pub(super) fn pr_color(info: &PaneInfo, theme: &Theme) -> Color {
    match info.pr_status {
        Some(s) if s.state == PrState::Open => match s.trouble() {
            Some(PrTrouble::ChecksFailed) => theme.error,
            Some(PrTrouble::ChangesRequested) => theme.waiting,
            None if s.checks == PrChecks::Passing => theme.ok,
            None => theme.muted,
        },
        _ => theme.muted,
    }
}

/// How long the pane has been in its state; empty when unknown.
pub(super) fn state_age(info: &PaneInfo) -> String {
    if info.state_since == 0 {
        String::new()
    } else {
        age_label(info.state_since, octo_protocol::now_ms())
    }
}

/// The pane's name, marked if it was brought back from an earlier server.
pub(super) fn display_name(info: &PaneInfo) -> String {
    if info.restored {
        format!("↻ {}", info.name)
    } else {
        info.name.clone()
    }
}

/// The files the pane has changed that other agents have changed too.
pub(super) fn shared_files(info: &PaneInfo) -> HashSet<&str> {
    info.overlaps
        .iter()
        .flat_map(|o| &o.files)
        .map(String::as_str)
        .collect()
}

/// `✉ N`, or nothing when no prompt is queued.
/// The space is for fonts that draw the envelope wider than its one cell.
pub(super) fn queue_badge(info: &PaneInfo) -> Option<String> {
    (!info.queued.is_empty()).then(|| format!("✉ {}", info.queued.len()))
}
