//! How an agent's token usage is drawn: `━━━╌╌ 62%`, or `62% · 120k`.

use octo_protocol::TokenUsage;
use ratatui::style::Stylize;
use ratatui::text::Span;

use crate::theme::Theme;
use crate::view::width;

/// `950`, `12k`, `1.2M`. Rounded down.
pub fn tokens(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{}k", n / 1_000),
        _ => {
            let tenths = n / 100_000;
            match tenths % 10 {
                0 => format!("{}M", tenths / 10),
                t => format!("{}.{t}M", tenths / 10),
            }
        }
    }
}

/// How full the context is, colored as it fills up. `None` if unknown.
pub fn percent(u: &TokenUsage, theme: &Theme) -> Option<Span<'static>> {
    let percent = u.percent()?;
    let color = match percent {
        95.. => theme.error,
        80.. => theme.warn,
        _ => theme.muted,
    };
    Some(Span::raw(format!("{percent}%")).fg(color))
}

/// How full the context is, then the session's tokens, in at most `room`
/// columns. The tokens go first. Without a known percentage, tokens only.
pub fn compact(u: &TokenUsage, room: usize, theme: &Theme) -> Vec<Span<'static>> {
    let total = tokens(u.input.saturating_add(u.output));
    let Some(percent) = percent(u, theme) else {
        if width(&total) > room {
            return Vec::new();
        }
        return vec![Span::raw(total).fg(theme.muted)];
    };
    if percent.width() > room {
        return Vec::new();
    }
    let rest = format!(" · {total}");
    let fits = percent.width() + width(&rest) <= room;
    let mut spans = vec![percent];
    if fits {
        spans.push(Span::raw(rest).fg(theme.muted));
    }
    spans
}

/// The percentage from which a gauge also shows the session's tokens.
const NEARLY_FULL: u128 = 80;

/// A thin 5-cell line of how full the context is and its percentage, in at
/// most `room` columns: `━━━╌╌ 62%`. The tokens follow once it is nearly full.
/// Without room for the line, the percentage alone; if that is unknown,
/// [`compact`].
pub fn gauge(u: &TokenUsage, room: usize, theme: &Theme) -> Vec<Span<'static>> {
    const CELLS: usize = 5;
    let (Some(percent), Some(label)) = (u.percent(), percent(u, theme)) else {
        return compact(u, room, theme);
    };
    if room < CELLS + 1 + label.width() {
        return if label.width() <= room {
            vec![label]
        } else {
            Vec::new()
        };
    }
    // Half cells, to the nearest one. Any use at all shows.
    let steps = CELLS as u128 * 2;
    let least = u128::from(u.context > 0);
    let halves = ((percent * steps + 50) / 100).clamp(least, steps) as usize;
    let mut line = "━".repeat(halves / 2);
    if halves % 2 == 1 {
        line.push('╸');
    }
    let empty = CELLS - halves.div_ceil(2);
    let color = match percent {
        95.. => theme.error,
        NEARLY_FULL.. => theme.warn,
        _ => theme.tab,
    };
    let mut spans = Vec::new();
    if halves > 0 {
        spans.push(Span::raw(line).fg(color));
    }
    if empty > 0 {
        spans.push(Span::raw("╌".repeat(empty)).fg(theme.muted));
    }
    spans.push(Span::raw(" "));
    if percent >= NEARLY_FULL {
        spans.extend(compact(u, room - CELLS - 1, theme));
    } else {
        spans.push(label);
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(context: u64, window: Option<u64>) -> TokenUsage {
        TokenUsage {
            context,
            window,
            input: 100_000,
            output: 20_000,
            used_percent: None,
        }
    }

    fn text(u: &TokenUsage, room: usize) -> String {
        compact(u, room, &Theme::default())
            .iter()
            .map(|s| s.content.as_ref())
            .collect()
    }

    #[test]
    fn tokens_are_shortened() {
        assert_eq!(tokens(950), "950");
        assert_eq!(tokens(1_000), "1k");
        assert_eq!(tokens(12_900), "12k");
        assert_eq!(tokens(999_999), "999k");
        assert_eq!(tokens(1_000_000), "1M");
        assert_eq!(tokens(1_250_000), "1.2M");
    }

    #[test]
    fn compact_drops_the_tokens_then_everything() {
        let u = usage(124_000, Some(200_000));
        assert_eq!(text(&u, 40), "62% · 120k");
        assert_eq!(text(&u, 10), "62% · 120k");
        assert_eq!(text(&u, 9), "62%");
        assert_eq!(text(&u, 3), "62%");
        assert_eq!(text(&u, 2), "");
    }

    #[test]
    fn compact_without_a_window_shows_tokens_only() {
        let u = usage(124_000, None);
        assert_eq!(text(&u, 4), "120k");
        assert_eq!(text(&u, 3), "");
    }

    #[test]
    fn compact_colors_a_filling_context() {
        let theme = Theme::default();
        let color = |context| compact(&usage(context, Some(100)), 40, &theme)[0].style.fg;
        assert_eq!(color(79), Some(theme.muted));
        assert_eq!(color(80), Some(theme.warn));
        assert_eq!(color(94), Some(theme.warn));
        assert_eq!(color(95), Some(theme.error));
    }

    fn gauge_text(u: &TokenUsage, room: usize) -> String {
        gauge(u, room, &Theme::default())
            .iter()
            .map(|s| s.content.as_ref())
            .collect()
    }

    #[test]
    fn gauge_drops_the_tokens_then_the_line() {
        let u = usage(182_000, Some(200_000));
        assert_eq!(gauge_text(&u, 40), "━━━━╸ 91% · 120k");
        assert_eq!(gauge_text(&u, 16), "━━━━╸ 91% · 120k");
        assert_eq!(gauge_text(&u, 15), "━━━━╸ 91%");
        assert_eq!(gauge_text(&u, 9), "━━━━╸ 91%");
        assert_eq!(gauge_text(&u, 8), "91%");
        assert_eq!(gauge_text(&u, 2), "");
    }

    #[test]
    fn gauge_shows_tokens_only_when_nearly_full() {
        let text = |context| gauge_text(&usage(context, Some(100)), 40);
        assert_eq!(text(62), "━━━╌╌ 62%");
        assert_eq!(text(79), "━━━━╌ 79%");
        assert_eq!(text(80), "━━━━╌ 80% · 120k");
        // No tokens in a narrow one either, though they would fit.
        assert_eq!(gauge_text(&usage(5, Some(100)), 7), "5%");
    }

    #[test]
    fn gauge_fills_by_half_cells() {
        let line = |context| gauge_text(&usage(context, Some(1000)), 10);
        assert!(line(0).starts_with("╌╌╌╌╌ "));
        assert!(line(1).starts_with("╸╌╌╌╌ "));
        assert!(line(180).starts_with("━╌╌╌╌ "));
        assert!(line(300).starts_with("━╸╌╌╌ "));
        assert!(line(1000).starts_with("━━━━━ "));
        assert!(line(1500).starts_with("━━━━━ "));
    }

    #[test]
    fn gauge_without_a_window_shows_tokens_only() {
        assert_eq!(gauge_text(&usage(124_000, None), 40), "120k");
    }

    #[test]
    fn a_reported_percentage_beats_the_computed_one() {
        // 61k of 1M is 6%, but Claude Code says 15%.
        let u = TokenUsage {
            used_percent: Some(15),
            ..usage(61_000, Some(1_000_000))
        };
        assert_eq!(u.percent(), Some(15));
        assert_eq!(gauge_text(&u, 40), "━╌╌╌╌ 15%");
        // It needs no window either.
        let u = TokenUsage {
            used_percent: Some(85),
            ..usage(61_000, None)
        };
        assert_eq!(gauge_text(&u, 40), "━━━━╸ 85% · 120k");
    }

    #[test]
    fn gauge_colors_a_filling_context() {
        let theme = Theme::default();
        let color = |context| gauge(&usage(context, Some(100)), 40, &theme)[0].style.fg;
        assert_eq!(color(79), Some(theme.tab));
        assert_eq!(color(80), Some(theme.warn));
        assert_eq!(color(95), Some(theme.error));
    }
}
