//! Plain-text search over a pane's screen.

use std::ops::Range;

/// Where a match starts in a pane's history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    /// 0 is the oldest line.
    pub line: usize,
    pub col: u16,
}

/// The search of scroll mode.
#[derive(Default)]
pub struct Search {
    pub text: String,
    /// Keys edit `text`.
    pub typing: bool,
    /// The scroll offset the search started from.
    pub origin: usize,
    /// `text` as a query; `None` while it is empty.
    pub query: Option<Query>,
    /// The current match as (row, column) of the view.
    pub current: Option<(u16, u16)>,
    /// The current match counted from the newest, and how many there are;
    /// (0, 0) if there is none.
    pub count: Option<(usize, usize)>,
}

/// What to look for. Case matters only if the text has an uppercase letter.
pub struct Query {
    chars: Vec<char>,
    fold: bool,
}

impl Query {
    /// `None` if `text` is empty.
    pub fn new(text: &str) -> Option<Query> {
        let fold = !text.chars().any(char::is_uppercase);
        let chars: Vec<char> = text.chars().map(|c| folded(c, fold)).collect();
        (!chars.is_empty()).then_some(Query { chars, fold })
    }

    /// The cell columns of the matches in a visible row, left to right and not
    /// overlapping. A match covers whole cells, so wide chars are never split.
    pub fn row_matches(&self, screen: &vt100::Screen, row: u16) -> Vec<Range<u16>> {
        let cols = screen.size().1.get();
        // Each char of the row with the columns of its cell.
        let mut text: Vec<(char, Range<u16>)> = Vec::with_capacity(usize::from(cols));
        for col in 0..cols {
            let Some(cell) = screen.cell(row, col) else {
                break;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let span = col..col + if cell.is_wide() { 2 } else { 1 };
            if cell.has_contents() {
                let chars = cell.contents().chars();
                text.extend(chars.map(|c| (folded(c, self.fold), span.clone())));
            } else {
                text.push((' ', span));
            }
        }

        let mut matches: Vec<Range<u16>> = Vec::new();
        for window in text.windows(self.chars.len()) {
            let (start, end) = (window[0].1.start, window[window.len() - 1].1.end);
            let free = matches.last().is_none_or(|m| m.end <= start);
            if free && window.iter().map(|(c, _)| c).eq(&self.chars) {
                matches.push(start..end);
            }
        }
        matches
    }
}

fn folded(c: char, fold: bool) -> char {
    if fold {
        c.to_lowercase().next().unwrap_or(c)
    } else {
        c
    }
}

#[cfg(test)]
// A list with one match is a list of one range.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use std::num::NonZeroU16;

    use super::*;

    fn matches(query: &str, cols: u16, data: &str) -> Vec<Range<u16>> {
        let nz = |v| NonZeroU16::new(v).unwrap();
        let mut p = vt100::Parser::new(nz(1), nz(cols), 0);
        p.process(data.as_bytes());
        Query::new(query).unwrap().row_matches(p.screen(), 0)
    }

    #[test]
    fn empty_query_is_none() {
        assert!(Query::new("").is_none());
    }

    #[test]
    fn case_matters_only_with_an_uppercase_letter() {
        assert_eq!(matches("foo", 12, "Foo foo"), [0..3, 4..7]);
        assert_eq!(matches("Foo", 12, "Foo foo"), [0..3]);
        assert_eq!(matches("ñu", 6, "ÑU"), [0..2]);
    }

    #[test]
    fn matches_do_not_overlap() {
        assert_eq!(matches("aa", 8, "aaaaa"), [0..2, 2..4]);
    }

    #[test]
    fn blank_cells_are_spaces() {
        // The cursor jumps over cells that are never written.
        assert_eq!(matches("a  b", 8, "a\x1b[4Gb"), [0..4]);
        assert_eq!(matches("b ", 4, "a\x1b[4Gb"), Vec::<Range<u16>>::new());
        assert_eq!(matches("b ", 5, "a\x1b[4Gb"), [3..5]);
    }

    #[test]
    fn wide_chars_are_covered_whole() {
        // Cells: 世 at 0-1, x at 2, 界 at 3-4.
        assert_eq!(matches("x界", 8, "世x界"), [2..5]);
        assert_eq!(matches("世", 8, "世x界"), [0..2]);
    }

    #[test]
    fn combining_marks_stay_with_their_cell() {
        assert_eq!(matches("e", 6, "e\u{301}e"), [0..1, 1..2]);
    }
}
