//! Compact "how long ago" labels.

/// Formats the time from `since_ms` to `now_ms` as `42s`, `5m`, `3h` or `2d`.
/// `since_ms == 0` (unknown) gives `-`; a clock that went backwards gives `0s`.
pub fn age_label(since_ms: u64, now_ms: u64) -> String {
    if since_ms == 0 {
        return "-".into();
    }
    let s = now_ms.saturating_sub(since_ms) / 1000;
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m", s / 60),
        3600..=86399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_labels() {
        assert_eq!(age_label(0, 5000), "-");
        assert_eq!(age_label(1000, 43_000), "42s");
        assert_eq!(age_label(1000, 1000 + 5 * 60_000), "5m");
        assert_eq!(age_label(1000, 1000 + 3 * 3_600_000), "3h");
        assert_eq!(age_label(1000, 1000 + 2 * 86_400_000), "2d");
        assert_eq!(age_label(9000, 1000), "0s");
    }
}
