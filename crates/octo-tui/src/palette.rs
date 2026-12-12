//! The command palette: its rows, and how typed text matches and orders them.

use std::cmp::Reverse;

use octo_protocol::{PaneId, WorkspaceId};

use crate::commands::Command;

/// A row of the palette that can be picked. The selection is kept as a row,
/// not an index, so it stays put when rows come and go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteRow {
    Pane(PaneId),
    Workspace(WorkspaceId),
    Command(Command),
}

/// One line of the palette's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteLine {
    Heading(&'static str),
    Row(PaletteRow),
}

/// A titled set of matching rows, each with its score.
pub type Matches = (&'static str, Vec<(u32, PaletteRow)>);

/// Lays `groups` out as lines: the best rows first within a group, and the
/// group with the best row first. Ties keep the given order, and a group
/// without rows is left out.
pub fn arrange(mut groups: Vec<Matches>) -> Vec<PaletteLine> {
    groups.retain(|(_, rows)| !rows.is_empty());
    for (_, rows) in &mut groups {
        rows.sort_by_key(|&(score, _)| Reverse(score));
    }
    groups.sort_by_key(|(_, rows)| Reverse(rows.first().map(|&(score, _)| score)));
    groups
        .into_iter()
        .flat_map(|(title, rows)| {
            let rows = rows.into_iter().map(|(_, row)| PaletteLine::Row(row));
            std::iter::once(PaletteLine::Heading(title)).chain(rows)
        })
        .collect()
}

/// Each matched letter.
const LETTER: u32 = 1;
/// On top, for a letter that starts a word.
const WORD_START: u32 = 8;
/// On top, for a letter right after the previous match.
const CONSECUTIVE: u32 = 8;
/// On top, for the first letter of the field.
const FIELD_START: u32 = 4;

/// How well `query` matches a row described by `fields`, higher being better.
/// Every whitespace-separated term has to be a subsequence of one field,
/// ignoring case. An empty query matches everything equally.
pub fn score(query: &str, fields: &[&str]) -> Option<u32> {
    let fields: Vec<Vec<char>> = fields.iter().map(|f| lower(f)).collect();
    query.split_whitespace().try_fold(0, |total, term| {
        let term = lower(term);
        let best = fields.iter().filter_map(|f| term_score(&term, f)).max()?;
        Some(total + best)
    })
}

/// One character for each of `text`, so positions stay comparable.
fn lower(text: &str) -> Vec<char> {
    text.chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect()
}

/// The score of the best way to find `term`'s letters in `field`, in order.
fn term_score(term: &[char], field: &[char]) -> Option<u32> {
    // `ends[i]`: best score with the latest letter matched at `field[i]`.
    let mut ends: Vec<Option<u32>> = Vec::new();
    for (k, &letter) in term.iter().enumerate() {
        let mut next = vec![None; field.len()];
        // Best of `ends` at least two places back, so not consecutive.
        let mut apart = None;
        for (i, &c) in field.iter().enumerate() {
            if k > 0 && i >= 2 {
                apart = apart.max(ends[i - 2]);
            }
            if c != letter {
                continue;
            }
            let before = if k == 0 {
                Some(0)
            } else {
                let adjacent = i.checked_sub(1).and_then(|p| ends[p]);
                apart.max(adjacent.map(|s| s + CONSECUTIVE))
            };
            let mut bonus = LETTER;
            if i == 0 {
                bonus += FIELD_START + WORD_START;
            } else if !field[i - 1].is_alphanumeric() {
                bonus += WORD_START;
            }
            next[i] = before.map(|s| s + bonus);
        }
        ends = next;
    }
    ends.into_iter().flatten().max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_query_matches_everything() {
        assert_eq!(score("", &["claude"]), Some(0));
        assert_eq!(score("  ", &[]), Some(0));
    }

    #[test]
    fn letters_must_appear_in_order() {
        assert!(score("cld", &["claude"]).is_some());
        assert!(score("CLA", &["claude"]).is_some());
        assert_eq!(score("dc", &["claude"]), None);
    }

    #[test]
    fn a_match_at_the_start_wins() {
        assert!(score("rev", &["Review diff"]) > score("rev", &["fix-reverse"]));
    }

    #[test]
    fn word_starts_and_consecutive_letters_win() {
        assert!(score("sd", &["split down"]) > score("sd", &["besides"]));
        assert!(score("oo", &["zoom"]) > score("oo", &["to do"]));
    }

    #[test]
    fn terms_can_match_different_fields() {
        let fields = ["api-server", "backend"];
        assert!(score("api back", &fields).is_some());
        assert_eq!(score("api front", &fields), None);
        // One term never spans two fields.
        assert_eq!(score("serverback", &fields), None);
    }

    #[test]
    fn non_ascii_text_matches() {
        assert!(score("ñan é", &["Ñandú", "café"]).is_some());
        assert!(score("i", &["İstanbul"]).is_some());
        assert_eq!(score("🐙🐙", &["🐙"]), None);
    }
}
