//! Comparing octo release versions.

/// Whether `candidate` is a later release than `current`. Only the numeric
/// `major.minor.patch` counts, with or without a leading `v`; false if either
/// version can't be read.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse(candidate), parse(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

fn parse(version: &str) -> Option<(u64, u64, u64)> {
    let version = version.strip_prefix('v').unwrap_or(version);
    // Pre-release and build suffixes are ignored.
    let numbers = version.split(['-', '+']).next()?;
    let mut parts = numbers.split('.').map(|part| part.parse::<u64>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_compares_numbers_not_text() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(is_newer("0.2.1", "0.2.0"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.1.9", "0.2.0"));
    }

    #[test]
    fn newer_ignores_the_v_and_suffixes() {
        assert!(is_newer("v0.4.0", "0.3.0"));
        assert!(is_newer("0.4.0-rc1", "v0.3.0"));
        assert!(!is_newer("0.4.0-rc1", "0.4.0"));
        assert!(!is_newer("0.4.0+build", "0.4.0"));
    }

    #[test]
    fn unreadable_versions_are_never_newer() {
        for bad in ["", "v", "1.0", "1.0.0.0", "1.x.0", "nightly"] {
            assert!(!is_newer(bad, "0.1.0"), "{bad:?}");
            assert!(!is_newer("9.0.0", bad), "{bad:?}");
        }
    }
}
