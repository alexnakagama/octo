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

/// How full the context window is, then the session's tokens, in at most
/// `room` columns. The tokens go first. Without a known window, tokens only.
pub fn compact(u: &TokenUsage, room: usize, theme: &Theme) -> Vec<Span<'static>> {
    let total = tokens(u.input.saturating_add(u.output));
    let Some(window) = u.window.filter(|&w| w > 0) else {
        if width(&total) > room {
            return Vec::new();
        }
        return vec![Span::raw(total).fg(theme.muted)];
    };
    let percent = u128::from(u.context) * 100 / u128::from(window);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(context: u64, window: Option<u64>) -> TokenUsage {
        TokenUsage {
            context,
            window,
            input: 100_000,
            output: 20_000,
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
}
