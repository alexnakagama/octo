//! Measuring, cutting and formatting text.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::theme::Theme;

/// The terminal columns `s` takes.
pub fn width(s: &str) -> usize {
    Span::raw(s).width()
}

fn char_width(c: char) -> usize {
    width(c.encode_utf8(&mut [0; 4]))
}

/// `s` cut to at most `max` columns, ending in `…` if anything was dropped.
pub fn truncate(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut used = 1; // The ellipsis.
    let mut out: String = s
        .chars()
        .take_while(|&c| {
            used += char_width(c);
            used <= max
        })
        .collect();
    out.push('…');
    // A sequence can be wider than the sum of its characters.
    while width(&out) > max {
        out.pop();
        out.pop();
        out.push('…');
    }
    out
}

/// Like [`truncate`], but keeps the end of `s`.
pub fn truncate_start(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut used = 1;
    let kept: usize = s
        .chars()
        .rev()
        .take_while(|&c| {
            used += char_width(c);
            used <= max
        })
        .map(char::len_utf8)
        .sum();
    let mut tail = &s[s.len() - kept..];
    loop {
        let out = format!("…{tail}");
        if width(&out) <= max {
            return out;
        }
        let mut chars = tail.chars();
        chars.next();
        tail = chars.as_str();
    }
}

/// `key action` pairs, as the status line and the dialogs list them.
pub fn hints(theme: &Theme, pairs: &[(&'static str, &'static str)]) -> Vec<Span<'static>> {
    let key_style = Style::default().fg(theme.accent).bold();
    let mut spans = Vec::new();
    for (i, &(key, action)) in pairs.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("  "));
        }
        spans.push(Span::styled(key, key_style));
        spans.push(Span::raw(format!(" {action}")));
    }
    spans
}

/// `line`, a single span, cut to `width` columns.
pub(super) fn fit_line(mut line: Line<'static>, width: usize) -> Line<'static> {
    for span in &mut line.spans {
        span.content = truncate(&span.content, width).into();
    }
    line
}

/// `folder` with the home directory written `~`.
pub(super) fn tilde(home: Option<&str>, folder: &str) -> String {
    match home.and_then(|home| folder.strip_prefix(home)) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => folder.to_owned(),
    }
}

/// File contents may hold tabs or escapes; never send them raw.
pub fn printable(s: &str) -> String {
    s.replace('\t', "    ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

/// Milliseconds since the Unix epoch.
pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The time of day (UTC) of `ms` since the epoch, as `HH:MM:SS UTC`.
pub(super) fn clock(ms: u64) -> String {
    let day = ms / 1000 % 86_400;
    format!("{:02}:{:02}:{:02} UTC", day / 3600, day / 60 % 60, day % 60)
}

/// How long ago `then` was, in the biggest unit that fits.
pub(super) fn ago(now: u64, then: u64) -> String {
    let secs = now.saturating_sub(then) / 1000;
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86_400 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86_400),
    }
}
