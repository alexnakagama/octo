//! The sidebar's one-line summary: how many agents are waiting, working, idle,
//! done or failed, each count after a dot in its state's color.

use octo_protocol::AgentState;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use crate::theme::Theme;

/// Rows the summary takes.
pub const HEIGHT: u16 = 1;

const DOT: &str = "●";
/// Columns before the first item, and between items.
const INDENT: usize = 1;
const GAP: usize = 2;

/// What an agent counts as in the summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Waiting,
    Working,
    Idle,
    Done,
    Failed,
}

/// The kinds in the order they are listed, which is also the order they are
/// kept in when the line is too narrow: what needs the user comes first.
const ORDER: [Kind; 5] = [
    Kind::Waiting,
    Kind::Working,
    Kind::Idle,
    Kind::Done,
    Kind::Failed,
];

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Waiting => "waiting",
            Kind::Working => "working",
            Kind::Idle => "idle",
            Kind::Done => "done",
            Kind::Failed => "failed",
        }
    }

    fn color(self, theme: &Theme) -> Color {
        match self {
            Kind::Waiting => theme.waiting,
            Kind::Working => theme.working,
            Kind::Idle => theme.idle,
            Kind::Done => theme.ok,
            Kind::Failed => theme.error,
        }
    }
}

/// The kind for an agent in `state`; an agent that needs attention counts as
/// waiting, like in the sidebar's glyphs.
pub fn kind(state: AgentState, needs_attention: bool) -> Kind {
    if needs_attention {
        return Kind::Waiting;
    }
    match state {
        AgentState::Starting | AgentState::Idle => Kind::Idle,
        AgentState::Working => Kind::Working,
        AgentState::Waiting => Kind::Waiting,
        AgentState::Exited { code: Some(0) } => Kind::Done,
        AgentState::Exited { .. } => Kind::Failed,
    }
}

/// The text of one item: `● 2 working`, or `● 2` without its label.
fn item(count: usize, kind: Kind, labeled: bool) -> String {
    if labeled {
        format!("{DOT} {count} {}", kind.label())
    } else {
        format!("{DOT} {count}")
    }
}

/// The summary of `kinds` in `width` columns, or `None` with no agents. The
/// first items that fit keep their labels and the rest are only counts; when
/// even the counts don't fit, the last kinds are left out.
pub fn line(kinds: &[Kind], width: usize, theme: &Theme) -> Option<Line<'static>> {
    let items: Vec<(Kind, usize)> = ORDER
        .iter()
        .map(|&k| (k, kinds.iter().filter(|&&x| x == k).count()))
        .filter(|&(_, n)| n > 0)
        .collect();
    if items.is_empty() {
        return None;
    }
    let text = |labeled: usize, shown: usize| -> Vec<(Kind, String)> {
        items[..shown]
            .iter()
            .enumerate()
            .map(|(i, &(k, n))| (k, item(n, k, i < labeled)))
            .collect()
    };
    let size = |t: &[(Kind, String)]| {
        INDENT
            + t.iter().map(|(_, s)| s.chars().count()).sum::<usize>()
            + GAP * t.len().saturating_sub(1)
    };
    let all = items.len();
    let chosen = (1..=all)
        .rev()
        .flat_map(|shown| (0..=shown).rev().map(move |labeled| (labeled, shown)))
        .map(|(labeled, shown)| text(labeled, shown))
        .find(|t| size(t) <= width)
        // Not even one item: show it cut off rather than nothing.
        .unwrap_or_else(|| text(0, 1));

    let mut spans = vec![Span::raw(" ".repeat(INDENT))];
    for (i, (k, s)) in chosen.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(" ".repeat(GAP)));
        }
        let (dot, rest) = s.split_at(DOT.len());
        spans.push(Span::styled(
            dot.to_string(),
            Style::default().fg(k.color(theme)),
        ));
        spans.push(Span::styled(
            rest.to_string(),
            Style::default().fg(theme.muted),
        ));
    }
    Some(Line::from(spans))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(kinds: &[Kind], width: usize) -> String {
        line(kinds, width, &Theme::default())
            .map(|l| l.to_string())
            .unwrap_or_default()
    }

    #[test]
    fn no_agents_no_line() {
        assert!(line(&[], 40, &Theme::default()).is_none());
    }

    #[test]
    fn counts_each_kind_in_priority_order_and_skips_empty_ones() {
        let kinds = [
            Kind::Idle,
            Kind::Working,
            Kind::Working,
            Kind::Waiting,
            Kind::Idle,
        ];
        assert_eq!(text(&kinds, 60), " ● 1 waiting  ● 2 working  ● 2 idle");
    }

    #[test]
    fn labels_go_from_the_last_kinds_first_when_narrow() {
        let kinds = [Kind::Waiting, Kind::Working, Kind::Idle];
        // The full line is 35 wide.
        assert_eq!(text(&kinds, 35), " ● 1 waiting  ● 1 working  ● 1 idle");
        assert_eq!(text(&kinds, 34), " ● 1 waiting  ● 1 working  ● 1");
        assert_eq!(text(&kinds, 30), " ● 1 waiting  ● 1 working  ● 1");
        assert_eq!(text(&kinds, 29), " ● 1 waiting  ● 1  ● 1");
        assert_eq!(text(&kinds, 22), " ● 1 waiting  ● 1  ● 1");
        assert_eq!(text(&kinds, 21), " ● 1  ● 1  ● 1");
    }

    #[test]
    fn kinds_that_do_not_fit_are_left_out_from_the_end() {
        let kinds = [Kind::Waiting, Kind::Working, Kind::Idle];
        assert_eq!(text(&kinds, 9), " ● 1  ● 1");
        assert_eq!(text(&kinds, 4), " ● 1");
        assert_eq!(text(&kinds, 1), " ● 1");
    }

    #[test]
    fn never_wider_than_the_width_when_something_fits() {
        let kinds = [
            Kind::Waiting,
            Kind::Working,
            Kind::Idle,
            Kind::Done,
            Kind::Failed,
        ];
        for width in 4..60 {
            assert!(text(&kinds, width).chars().count() <= width, "{width}");
        }
    }

    #[test]
    fn dots_use_state_colors() {
        let theme = Theme::default();
        let l = line(&[Kind::Waiting, Kind::Failed], 60, &theme).unwrap();
        let dot = |i: usize| l.spans.iter().filter(|s| s.content == DOT).nth(i);
        assert_eq!(dot(0).unwrap().style.fg, Some(theme.waiting));
        assert_eq!(dot(1).unwrap().style.fg, Some(theme.error));
    }

    #[test]
    fn state_maps_to_kind() {
        assert_eq!(kind(AgentState::Starting, false), Kind::Idle);
        assert_eq!(kind(AgentState::Working, false), Kind::Working);
        assert_eq!(kind(AgentState::Working, true), Kind::Waiting);
        assert_eq!(
            kind(AgentState::Exited { code: Some(0) }, false),
            Kind::Done
        );
        assert_eq!(
            kind(AgentState::Exited { code: Some(1) }, false),
            Kind::Failed
        );
        assert_eq!(kind(AgentState::Exited { code: None }, false), Kind::Failed);
        assert_eq!(
            kind(AgentState::Exited { code: Some(0) }, true),
            Kind::Waiting
        );
    }
}
