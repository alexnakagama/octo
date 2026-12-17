//! How an agent's token usage is drawn: `62% · 120k`.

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

/// How full the context is, in percent: what the agent reported (ADR 0070),
/// else the tokens in the window divided by its size. `None` if neither is known.
pub fn percent(u: &TokenUsage) -> Option<u128> {
    u.used_percent.map(u128::from).or_else(|| {
        let window = u.window.filter(|&w| w > 0)?;
        Some(u128::from(u.context) * 100 / u128::from(window))
    })
}

/// How full the context is, then the session's tokens, in at most `room`
/// columns. The tokens go first. Without a known percentage, tokens only.
pub fn compact(u: &TokenUsage, room: usize, theme: &Theme) -> Vec<Span<'static>> {
    let total = tokens(u.input.saturating_add(u.output));
    let Some(percent) = percent(u) else {
        if width(&total) > room {
            return Vec::new();
        }
        return vec![Span::raw(total).fg(theme.muted)];
    };
    let color = match percent {
        95.. => theme.error,
        80.. => theme.warn,
        _ => theme.muted,
    };
    let percent = format!("{percent}%");
    if width(&percent) > room {
        return Vec::new();
    }
    let rest = format!(" · {total}");
    let fits = width(&percent) + width(&rest) <= room;
    let mut spans = vec![Span::raw(percent).fg(color)];
    if fits {
        spans.push(Span::raw(rest).fg(theme.muted));
    }
    spans
}

/// A 5-cell bar of how full the context is, then [`compact`], in at most
/// `room` columns. Without a known percentage or room for the bar, [`compact`] alone.
pub fn gauge(u: &TokenUsage, room: usize, theme: &Theme) -> Vec<Span<'static>> {
    const CELLS: usize = 5;
    let Some(percent) = percent(u) else {
        return compact(u, room, theme);
    };
    if room < CELLS + 1 + width(&format!("{percent}%")) {
        return compact(u, room, theme);
    }
    let cells = CELLS as u128;
    let least = u128::from(u.context > 0);
    let filled = (percent * cells).div_ceil(100).clamp(least, cells) as usize;
    let color = match percent {
        95.. => theme.error,
        80.. => theme.warn,
        _ => theme.ok,
    };
    let mut spans = Vec::new();
    if filled > 0 {
        spans.push(Span::raw("▰".repeat(filled)).fg(color));
    }
    if filled < CELLS {
        spans.push(Span::raw("▱".repeat(CELLS - filled)).fg(theme.muted));
    }
    spans.push(Span::raw(" "));
    spans.extend(compact(u, room - CELLS - 1, theme));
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
    fn gauge_drops_the_tokens_then_the_bar() {
        let u = usage(124_000, Some(200_000));
        assert_eq!(gauge_text(&u, 40), "▰▰▰▰▱ 62% · 120k");
        assert_eq!(gauge_text(&u, 16), "▰▰▰▰▱ 62% · 120k");
        assert_eq!(gauge_text(&u, 15), "▰▰▰▰▱ 62%");
        assert_eq!(gauge_text(&u, 9), "▰▰▰▰▱ 62%");
        assert_eq!(gauge_text(&u, 8), "62%");
        assert_eq!(gauge_text(&u, 2), "");
    }

    #[test]
    fn gauge_fills_by_rounding_up() {
        let bar = |context| gauge_text(&usage(context, Some(1000)), 10);
        assert!(bar(0).starts_with("▱▱▱▱▱ "));
        assert!(bar(1).starts_with("▰▱▱▱▱ "));
        assert!(bar(200).starts_with("▰▱▱▱▱ "));
        assert!(bar(210).starts_with("▰▰▱▱▱ "));
        assert!(bar(1500).starts_with("▰▰▰▰▰ "));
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
        assert_eq!(percent(&u), Some(15));
        assert_eq!(gauge_text(&u, 40), "▰▱▱▱▱ 15% · 120k");
        // It needs no window either.
        let u = TokenUsage {
            used_percent: Some(85),
            ..usage(61_000, None)
        };
        assert_eq!(gauge_text(&u, 40), "▰▰▰▰▰ 85% · 120k");
    }

    #[test]
    fn gauge_colors_a_filling_context() {
        let theme = Theme::default();
        let color = |context| gauge(&usage(context, Some(100)), 40, &theme)[0].style.fg;
        assert_eq!(color(79), Some(theme.ok));
        assert_eq!(color(80), Some(theme.warn));
        assert_eq!(color(95), Some(theme.error));
    }
}
