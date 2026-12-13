//! How an agent's running sub-agents are drawn: `⑂2`, or a tree of them.

use octo_protocol::{AgentState, Subagent};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};

use crate::theme::Theme;
use crate::view::{printable, state_glyph, truncate};

/// `⑂N`, or nothing when there are none.
pub fn badge(n: usize) -> Option<String> {
    (n > 0).then(|| format!("⑂{n}"))
}

/// One row per sub-agent in `width` columns, `├ ⠋ Explore · find the hook`,
/// the last one with `└`. Past `max` of them, a `└ +N more` row follows.
pub fn tree_lines(
    subs: &[Subagent],
    max: usize,
    width: u16,
    frame: usize,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let shown = subs.len().min(max);
    let more = subs.len() - shown;
    // The branch, the spinner and a space after each.
    let room = usize::from(width).saturating_sub(4);
    let (glyph, color) = state_glyph(AgentState::Working, frame, theme);
    let mut lines: Vec<Line<'static>> = subs[..shown]
        .iter()
        .enumerate()
        .map(|(i, sub)| {
            let branch = if i + 1 == shown && more == 0 {
                "└ "
            } else {
                "├ "
            };
            let label = if sub.text.is_empty() {
                sub.kind.clone()
            } else {
                format!("{} · {}", sub.kind, sub.text)
            };
            Line::from(vec![
                Span::raw(branch).fg(theme.muted),
                Span::raw(format!("{glyph} ")).fg(color),
                Span::raw(truncate(&printable(&label), room)).fg(theme.muted),
            ])
        })
        .collect();
    if more > 0 {
        lines.push(Line::from(format!("└ +{more} more")).fg(theme.muted));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(kind: &str, text: &str) -> Subagent {
        Subagent {
            id: text.to_owned(),
            kind: kind.to_owned(),
            text: text.to_owned(),
            since: 0,
        }
    }

    fn text(subs: &[Subagent], max: usize, width: u16) -> Vec<String> {
        tree_lines(subs, max, width, 0, &Theme::default())
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    #[test]
    fn badge_is_absent_without_subagents() {
        assert_eq!(badge(0), None);
        assert_eq!(badge(3).as_deref(), Some("⑂3"));
    }

    #[test]
    fn tree_ends_the_last_branch() {
        let subs = [sub("Explore", "find hooks"), sub("Plan", "")];
        assert_eq!(text(&subs, 3, 40), ["├ ⠋ Explore · find hooks", "└ ⠋ Plan"]);
        assert!(text(&[], 3, 40).is_empty());
    }

    #[test]
    fn tree_cuts_long_rows_and_counts_the_rest() {
        let subs = [
            sub("Explore", "find the hook pipeline"),
            sub("Plan", "b"),
            sub("Plan", "c"),
        ];
        assert_eq!(
            text(&subs, 2, 18),
            ["├ ⠋ Explore · fin…", "├ ⠋ Plan · b", "└ +1 more"]
        );
    }
}
