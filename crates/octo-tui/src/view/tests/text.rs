use super::*;

#[test]
fn truncate_ascii_and_tiny_widths() {
    assert_eq!(truncate("main", 4), "main");
    assert_eq!(truncate("feature", 4), "fea…");
    assert_eq!(truncate("feature", 1), "…");
    assert_eq!(truncate("feature", 0), "");
    assert_eq!(truncate_start("feature", 4), "…ure");
    assert_eq!(truncate_start("feature", 1), "…");
    assert_eq!(truncate_start("feature", 0), "");
    assert_eq!(truncate_start("main", 4), "main");
}

#[test]
fn truncate_counts_columns_of_wide_chars() {
    assert_eq!(truncate("修正する", 8), "修正する");
    assert_eq!(truncate("修正する", 5), "修正…");
    assert_eq!(truncate("修正する", 4), "修…");
    assert_eq!(truncate_start("修正する", 4), "…る");
    for max in 0..10 {
        assert!(width(&truncate("a⚠️修b", max)) <= max);
        assert!(width(&truncate_start("a⚠️修b", max)) <= max);
    }
}
