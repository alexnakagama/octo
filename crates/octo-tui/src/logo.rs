//! The welcome screen's octopus: a color gradient, slowly waving tentacles and
//! an occasional blink.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::theme::Theme;

const HEAD: [&str; 5] = [
    r"         .-----.",
    r"       .'       '.",
    r"      /  o     o  \",
    r"      |     u     |",
    r"      '.         .'",
];

/// The row of the head with the eyes, and how it looks during a blink.
const EYES: usize = 2;
const SHUT: &str = r"      /  -     -  \";
/// A blink starts every this many frames and lasts [`BLINK_FRAMES`]; the
/// first comes after a full pass of the wave.
const BLINK_EVERY: usize = 40;
const BLINK_AT: usize = 30;
const BLINK_FRAMES: usize = 2;

/// The tentacle rows of each pose. The first is at rest.
const TENTACLES: [[&str; 3]; 3] = [
    [
        r"   .--' / /| |\ \ '--.",
        r"  (  .-' / | | \ '-.  )",
        r"   '-'  (_/   \_)  '-'",
    ],
    [
        r"  .---' / /| |\ \ '---.",
        r"  /  .-' ( | | ) '-.  \",
        r"  '-'   \_)   (_/   '-'",
    ],
    [
        r"    .-' / /| |\ \ '-.",
        r"  \  .-' \ | | / '-.  /",
        r"    '-' (_/     \_) '-'",
    ],
];

const NAME: &str = r"         o c t o";

/// The order the poses are played in.
const WAVE: [usize; 4] = [0, 1, 0, 2];
/// Animation frames each step of the wave lasts.
const FRAMES_PER_POSE: usize = 4;

pub const WIDTH: u16 = 23;
pub const HEIGHT: u16 = 9;

/// The logo as it looks at animation frame `frame`, or at rest unless
/// `animate`.
pub fn lines(frame: usize, animate: bool, theme: &Theme) -> Vec<Line<'static>> {
    let frame = if animate { frame } else { 0 };
    let pose = WAVE[frame / FRAMES_PER_POSE % WAVE.len()];
    let blink = (BLINK_AT..BLINK_AT + BLINK_FRAMES).contains(&(frame % BLINK_EVERY));
    let mut head = HEAD;
    if blink {
        head[EYES] = SHUT;
    }
    let rows = head.iter().chain(&TENTACLES[pose]).chain([&NAME]);
    // The gradient runs diagonally: a row counts for two columns.
    let span = f32::from(WIDTH - 1 + 2 * (HEIGHT - 1));
    (0..HEIGHT)
        .zip(rows)
        .map(|(row, text)| {
            let mut style = Style::default();
            if row == HEIGHT - 1 {
                style = style.bold();
            }
            let spans: Vec<Span> = (0..WIDTH)
                .zip(text.chars())
                .map(|(col, c)| {
                    let t = f32::from(col + 2 * row) / span;
                    Span::styled(c.to_string(), style.fg(theme.logo_color(t)))
                })
                .collect();
            Line::from(spans)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use ratatui::style::Modifier;

    use super::*;

    fn text(frame: usize) -> Vec<String> {
        lines(frame, true, &Theme::default())
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn every_pose_fits() {
        for row in HEAD
            .iter()
            .chain([&SHUT])
            .chain(TENTACLES.iter().flatten())
            .chain([&NAME])
        {
            assert!(row.is_ascii(), "{row}");
            assert!(row.len() <= usize::from(WIDTH), "{row}");
        }
        assert_eq!(text(0).len(), usize::from(HEIGHT));
    }

    #[test]
    fn only_the_tentacles_move() {
        let rest = text(0);
        for frame in [4, 12] {
            let posed = text(frame);
            for (row, (a, b)) in rest.iter().zip(&posed).enumerate() {
                assert_eq!(a != b, (5..8).contains(&row), "frame {frame} row {row}");
            }
        }
    }

    #[test]
    fn the_wave_returns_to_rest_between_poses() {
        assert_eq!(text(3), text(0));
        assert_eq!(text(8), text(0));
        assert_ne!(text(4), text(12));
        assert_eq!(text(16), text(0));
    }

    #[test]
    fn the_eyes_blink_now_and_then() {
        let shut = |frame| text(frame)[EYES].contains('-');
        let blinks: Vec<usize> = (0..80).filter(|&f| shut(f)).collect();
        assert_eq!(blinks, [30, 31, 70, 71]);
    }

    #[test]
    fn without_animation_the_logo_stays_at_rest() {
        let theme = Theme::default();
        for frame in [4, 12, 30] {
            assert_eq!(lines(frame, false, &theme), lines(0, false, &theme));
        }
    }

    #[test]
    fn the_gradient_runs_diagonally_and_the_name_is_bold() {
        let theme = Theme::default();
        let art = lines(0, true, &theme);
        let first = &art[0].spans[0];
        let last = art[8].spans.last().unwrap();
        assert_eq!(first.style.fg, Some(theme.logo_color(0.0)));
        assert_ne!(first.style.fg, last.style.fg);
        assert_eq!(art[2].spans[2].style.fg, art[1].spans[4].style.fg);
        assert!(last.style.add_modifier.contains(Modifier::BOLD));
        assert!(!first.style.add_modifier.contains(Modifier::BOLD));
    }
}
