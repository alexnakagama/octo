//! The sidebar's small octopus: a head and one arm per agent, each arm posed
//! and colored by its agent's state.

use octo_protocol::AgentState;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::theme::Theme;

pub const WIDTH: u16 = 20;
pub const HEIGHT: u16 = 6;
/// The most arms drawn; more agents are counted as `+N`.
pub const MAX_ARMS: usize = 8;

/// Columns each arm takes, and the columns all the arms together may take.
const ARM_WIDTH: usize = 2;
const ARMS_WIDTH: usize = MAX_ARMS * ARM_WIDTH;
/// The rows the head and the arms take.
const HEAD_ROWS: usize = 3;
const ARM_ROWS: usize = 3;
/// Narrowest and widest head; it grows with the arms so they hang from it.
const HEAD_MIN: usize = 10;
const HEAD_MAX: usize = ARMS_WIDTH;
/// Same timing as the logo's blink.
const BLINK_EVERY: usize = 40;
const BLINK_AT: usize = 30;
const BLINK_FRAMES: usize = 2;
/// Animation frames each step of an arm's sway or wave lasts.
const FRAMES_PER_POSE: usize = 4;

/// What an arm looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arm {
    Idle,
    Working,
    Waiting,
    Ok,
    Failed,
}

/// The arm for an agent in `state`; an agent that needs attention counts as
/// waiting, like in the sidebar's glyphs.
pub fn arm(state: AgentState, needs_attention: bool) -> Arm {
    if needs_attention {
        return Arm::Waiting;
    }
    match state {
        AgentState::Starting | AgentState::Idle => Arm::Idle,
        AgentState::Working => Arm::Working,
        AgentState::Waiting => Arm::Waiting,
        AgentState::Exited { code: Some(0) } => Arm::Ok,
        AgentState::Exited { .. } => Arm::Failed,
    }
}

/// The three rows of an arm in the pose `step` (0 or 1) of its motion.
fn pose(arm: Arm, step: usize) -> [&'static str; ARM_ROWS] {
    match (arm, step) {
        // Curled up.
        (Arm::Idle, _) => ["  ", "( ", " '"],
        // Swaying from side to side.
        (Arm::Working, 0) => ["/ ", " \\", "/ "],
        (Arm::Working, _) => [" \\", "/ ", " \\"],
        // Raised and waving.
        (Arm::Waiting, 0) => ["\\ ", "| ", "| "],
        (Arm::Waiting, _) => [" /", "| ", "| "],
        // Limp.
        (Arm::Ok, _) => ["  ", "  ", "._"],
        (Arm::Failed, _) => ["  ", "  ", "_x"],
    }
}

fn arm_color(arm: Arm, theme: &Theme) -> ratatui::style::Color {
    match arm {
        Arm::Idle => theme.idle,
        Arm::Working => theme.working,
        Arm::Waiting => theme.waiting,
        Arm::Ok => theme.ok,
        Arm::Failed => theme.error,
    }
}

/// The rounded head for `arms` arms, `w` columns wide (even).
fn head(arms: usize, blink: bool) -> [String; HEAD_ROWS] {
    let w = (arms * ARM_WIDTH + 2).clamp(HEAD_MIN, HEAD_MAX);
    let inner = w - 2;
    let gap = if inner >= 10 { 4 } else { 2 };
    let pad = (inner - 2 - gap) / 2;
    let eye = if blink { '-' } else { 'o' };
    [
        format!(" .{}. ", "-".repeat(w - 4)),
        format!(
            "({}{eye}{}{eye}{})",
            " ".repeat(pad),
            " ".repeat(gap),
            " ".repeat(pad)
        ),
        format!(" \\{}/ ", "_".repeat(w - 4)),
    ]
}

/// The octopus with one arm per entry of `arms` (the first [`MAX_ARMS`]), and
/// `+extra` after them when `extra > 0`, at animation frame `frame`. Without
/// `animate` the arms hold their first pose and the eyes stay open.
pub fn lines(
    arms: &[Arm],
    extra: usize,
    frame: usize,
    animate: bool,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let frame = if animate { frame } else { 0 };
    let step = frame / FRAMES_PER_POSE % 2;
    let blink = (BLINK_AT..BLINK_AT + BLINK_FRAMES).contains(&(frame % BLINK_EVERY));
    let arms = &arms[..arms.len().min(MAX_ARMS)];

    let blank = (' ', Style::default());
    let mut grid = vec![vec![blank; usize::from(WIDTH)]; usize::from(HEIGHT)];

    // The head, with the logo's diagonal gradient.
    let span = f32::from(WIDTH - 1 + 2 * (HEIGHT - 1));
    let head = head(arms.len(), blink);
    let head_col = (ARMS_WIDTH - head[0].len()) / 2;
    for (row, text) in head.iter().enumerate() {
        for (i, c) in text.chars().enumerate() {
            let col = head_col + i;
            let t = (col + 2 * row) as f32 / span;
            grid[row][col] = (c, Style::default().fg(theme.logo_color(t)));
        }
    }

    // The arms, centered under the head.
    let start = (ARMS_WIDTH - arms.len() * ARM_WIDTH) / 2;
    for (i, &a) in arms.iter().enumerate() {
        let style = Style::default().fg(arm_color(a, theme));
        for (row, text) in pose(a, step).iter().enumerate() {
            for (j, c) in text.chars().enumerate() {
                grid[HEAD_ROWS + row][start + i * ARM_WIDTH + j] = (c, style);
            }
        }
    }

    if extra > 0 {
        let style = Style::default().fg(theme.idle).bold();
        let room = usize::from(WIDTH) - ARMS_WIDTH;
        let text: String = format!("+{extra}").chars().take(room).collect();
        for (j, c) in text.chars().enumerate() {
            grid[usize::from(HEIGHT) - 1][ARMS_WIDTH + j] = (c, style);
        }
    }

    grid.into_iter()
        .map(|mut row| {
            while row.last().is_some_and(|(c, _)| *c == ' ') {
                row.pop();
            }
            Line::from(
                row.into_iter()
                    .map(|(c, style)| Span::styled(c.to_string(), style))
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The row of the head with the eyes.
    const EYES: usize = 1;
    const ALL: [Arm; 5] = [Arm::Idle, Arm::Working, Arm::Waiting, Arm::Ok, Arm::Failed];

    fn text(arms: &[Arm], extra: usize, frame: usize, animate: bool) -> Vec<String> {
        lines(arms, extra, frame, animate, &Theme::default())
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn every_pose_fits() {
        for n in 0..=MAX_ARMS {
            for blink in [false, true] {
                for row in head(n, blink) {
                    assert!(row.is_ascii() && row.len() <= ARMS_WIDTH, "{row}");
                }
            }
        }
        for a in ALL {
            for step in 0..2 {
                for row in pose(a, step) {
                    assert!(row.is_ascii() && row.len() == ARM_WIDTH, "{row}");
                }
            }
        }
        for frame in [0, 4, 30] {
            for extra in [0, 7, 123] {
                let rows = text(&[Arm::Working; 12], extra, frame, true);
                assert_eq!(rows.len(), usize::from(HEIGHT));
                assert!(
                    rows.iter().all(|r| r.len() <= usize::from(WIDTH)),
                    "{rows:?}"
                );
            }
        }
        assert_eq!(text(&[], 0, 0, true).len(), usize::from(HEIGHT));
    }

    #[test]
    fn each_arm_has_its_own_shape() {
        let shapes: Vec<_> = ALL
            .iter()
            .map(|&a| text(&[a], 0, 0, true)[HEAD_ROWS..].to_vec())
            .collect();
        for (i, a) in shapes.iter().enumerate() {
            for b in &shapes[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn working_and_waiting_arms_move_the_rest_hold_still() {
        for a in ALL {
            let moves = text(&[a], 0, 0, true) != text(&[a], 0, FRAMES_PER_POSE, true);
            assert_eq!(moves, matches!(a, Arm::Working | Arm::Waiting), "{a:?}");
        }
        assert_eq!(
            text(&[Arm::Working], 0, 0, true),
            text(&[Arm::Working], 0, 8, true)
        );
    }

    #[test]
    fn without_animation_the_first_pose_holds() {
        for frame in [4, 30] {
            assert_eq!(text(&ALL, 0, frame, false), text(&ALL, 0, 0, false));
        }
    }

    #[test]
    fn extra_shows_only_when_there_are_more() {
        assert!(
            !text(&[Arm::Idle; 8], 0, 0, true)
                .iter()
                .any(|r| r.contains('+'))
        );
        assert!(text(&[Arm::Idle; 8], 2, 0, true)[HEIGHT as usize - 1].ends_with("+2"));
    }

    #[test]
    fn arms_past_the_maximum_are_cut() {
        assert_eq!(
            text(&[Arm::Working; 12], 0, 0, true),
            text(&[Arm::Working; 8], 0, 0, true)
        );
    }

    #[test]
    fn the_eyes_blink_now_and_then() {
        let shut = |frame| text(&[], 0, frame, true)[EYES].contains('-');
        let blinks: Vec<usize> = (0..80).filter(|&f| shut(f)).collect();
        assert_eq!(blinks, [30, 31, 70, 71]);
    }

    #[test]
    fn arms_use_state_colors() {
        let theme = Theme::default();
        let color = |a| {
            lines(&[a], 0, 0, true, &theme)[HEAD_ROWS..]
                .iter()
                .flat_map(|l| &l.spans)
                .find_map(|s| (s.content != " ").then_some(s.style.fg))
        };
        assert_eq!(color(Arm::Waiting), Some(Some(theme.waiting)));
        assert_eq!(color(Arm::Failed), Some(Some(theme.error)));
    }

    #[test]
    fn state_maps_to_arm() {
        assert_eq!(arm(AgentState::Starting, false), Arm::Idle);
        assert_eq!(arm(AgentState::Working, false), Arm::Working);
        assert_eq!(arm(AgentState::Working, true), Arm::Waiting);
        assert_eq!(arm(AgentState::Exited { code: Some(0) }, false), Arm::Ok);
        assert_eq!(
            arm(AgentState::Exited { code: Some(1) }, false),
            Arm::Failed
        );
        assert_eq!(arm(AgentState::Exited { code: None }, false), Arm::Failed);
        assert_eq!(
            arm(AgentState::Exited { code: Some(0) }, true),
            Arm::Waiting
        );
    }
}
