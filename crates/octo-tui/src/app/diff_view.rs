//! The state of the diff view: cursor, folds and side-by-side rows.

use std::collections::HashMap;

use octo_protocol::PaneId;

use crate::highlight::Tokens;
use crate::review;
use crate::review::{Parsed, RowKind};

/// Whether a diff opens with old and new code side by side.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DiffSplit {
    /// Side by side when the code area is at least [`SPLIT_FROM`] wide.
    #[default]
    Auto,
    On,
    Off,
}

/// The narrowest code area that `DiffSplit::Auto` splits.
pub(super) const SPLIT_FROM: u16 = 120;

/// The changes in a pane's worktree, as last fetched from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffView {
    pub pane: PaneId,
    pub lines: Vec<String>,
    /// Index into `visible` of the first row on screen.
    pub offset: usize,
    /// The server cut the diff short.
    pub truncated: bool,
    /// The files and line numbers found in `lines`.
    pub parsed: Parsed,
    /// The row that keys act on.
    pub cursor: usize,
    /// Where a range of rows was started.
    pub anchor: Option<usize>,
    /// Whether each file is marked as viewed, which folds it to its header.
    pub viewed: Vec<bool>,
    /// The rows of `lines` on show, in order: all but header noise and the
    /// insides of folded files.
    pub visible: Vec<usize>,
    /// The syntax tokens of each row of `lines`; empty when highlighting is off.
    pub tokens: Tokens,
    /// Old and new code side by side. A pair of changed rows is then one row
    /// on show, represented by its removed row.
    pub split: bool,
}

impl DiffView {
    pub(super) fn new(pane: PaneId, lines: Vec<String>, truncated: bool) -> DiffView {
        let parsed = review::parse(&lines);
        let mut diff = DiffView {
            pane,
            viewed: vec![false; parsed.files.len()],
            visible: Vec::new(),
            tokens: Tokens::new(),
            parsed,
            lines,
            offset: 0,
            truncated,
            cursor: 0,
            anchor: None,
            split: false,
        };
        diff.visible = diff.shown_rows();
        diff
    }

    /// The rows that are neither header noise nor folded away.
    pub(super) fn shown_rows(&self) -> Vec<usize> {
        (0..self.lines.len())
            .filter(|&row| {
                let file = self.parsed.rows.get(row).and_then(|r| r.file);
                self.parsed.hidden.get(row) != Some(&true)
                    && self.representative(row) == row
                    && (file.is_none_or(|f| self.viewed.get(f) != Some(&true)) || self.is_fold(row))
            })
            .collect()
    }

    /// The row that stands for `row` on screen: its partner for the added row
    /// of a pair shown side by side, otherwise `row` itself.
    pub(super) fn representative(&self, row: usize) -> usize {
        let added = self
            .parsed
            .rows
            .get(row)
            .is_some_and(|r| r.kind == RowKind::Added);
        match self.parsed.partner.get(&row) {
            Some(&removed) if self.split && added => removed,
            _ => row,
        }
    }

    /// Switches between one column and two. The cursor and a range stay on
    /// their code.
    pub(super) fn set_split(&mut self, on: bool, page: usize) {
        let top = self.visible_row(self.offset);
        self.split = on;
        self.visible = self.shown_rows();
        self.anchor = self.anchor.map(|row| self.representative(row));
        self.offset = self.visible_index(top);
        self.move_to(self.cursor, page);
    }

    /// Whether `row` is all that shows of a viewed file.
    pub(super) fn is_fold(&self, row: usize) -> bool {
        self.parsed
            .rows
            .get(row)
            .and_then(|r| r.file)
            .is_some_and(|f| {
                self.viewed.get(f) == Some(&true)
                    && self.parsed.files.get(f).is_some_and(|f| f.first_row == row)
            })
    }

    /// Where `row` is in `visible`; a row left out counts as the one before it.
    fn visible_index(&self, row: usize) -> usize {
        let row = self.representative(row);
        self.visible
            .partition_point(|&v| v <= row)
            .saturating_sub(1)
    }

    fn visible_row(&self, index: usize) -> usize {
        self.visible.get(index).copied().unwrap_or(0)
    }

    /// Folds the files marked in `viewed` and unfolds the rest. The top row
    /// stays where it is, unless the cursor needs it to move.
    pub(super) fn set_viewed(&mut self, viewed: Vec<bool>, page: usize) {
        let top = self.visible_row(self.offset);
        self.viewed = viewed;
        self.visible = self.shown_rows();
        let shown = |row: usize| self.visible.binary_search(&row).is_ok();
        if self.anchor.is_some_and(|a| !shown(a) || self.is_fold(a)) {
            self.anchor = None;
        }
        self.offset = self.visible_index(top);
        self.move_to(self.cursor, page);
    }

    /// First and last row the range can reach: the hunk, or the file header,
    /// it was started in. Without a range, every row.
    fn bounds(&self) -> (usize, usize) {
        let end = self.lines.len().saturating_sub(1);
        let Some(anchor) = self.anchor else {
            return (0, end);
        };
        let starts = |&i: &usize| {
            self.parsed.rows.get(i).is_some_and(|r| {
                r.kind == RowKind::Hunk
                    || r.file
                        .and_then(|f| self.parsed.files.get(f))
                        .is_some_and(|f| f.first_row == i)
            })
        };
        let first = (0..=anchor).rev().find(starts).unwrap_or(0);
        let last = (anchor + 1..=end).find(starts).map_or(end, |i| i - 1);
        (first, last)
    }

    /// First and last row a comment made now would cover.
    pub fn selected_rows(&self) -> (usize, usize) {
        let (first, last) = self.bounds();
        let cursor = self.cursor.clamp(first, last.max(first));
        let anchor = self.anchor.unwrap_or(cursor);
        let (mut from, mut to) = (anchor.min(cursor), anchor.max(cursor));
        if self.split {
            // Only of the rows on show: a partner's partners aren't selected.
            let shown = self.visible.partition_point(|&v| v < from)
                ..self.visible.partition_point(|&v| v <= to);
            for row in self.visible.get(shown).unwrap_or_default() {
                if let Some(&partner) = self.parsed.partner.get(row) {
                    (from, to) = (from.min(partner), to.max(partner));
                }
            }
        }
        (from, to)
    }

    /// Puts the cursor on `row`, scrolling no more than needed to show it in
    /// `page` rows.
    pub(super) fn move_to(&mut self, row: usize, page: usize) {
        let (first, last) = self.bounds();
        let at = self.visible_index(row.clamp(first, last.max(first)));
        self.cursor = self.visible_row(at);
        self.offset = self
            .offset
            .max((at + 1).saturating_sub(page))
            .min(at)
            .min(self.visible.len().saturating_sub(page));
    }

    /// Moves the cursor `delta` rows of those on show.
    pub(super) fn move_by(&mut self, delta: isize, page: usize) {
        let at = self.visible_index(self.cursor).saturating_add_signed(delta);
        let at = at.min(self.visible.len().saturating_sub(1));
        self.move_to(self.visible_row(at), page);
    }

    /// Scrolls to `offset`, taking the cursor along if it would be left out.
    pub(super) fn scroll_to(&mut self, offset: usize, page: usize) {
        self.offset = offset.min(self.visible.len().saturating_sub(page));
        let at = self
            .visible_index(self.cursor)
            .clamp(self.offset, self.offset + page - 1)
            .min(self.visible.len().saturating_sub(1));
        self.cursor = self.visible_row(at);
    }

    /// The first row of the next file, or of the previous one.
    pub(super) fn file_row(&self, next: bool) -> Option<usize> {
        let mut rows = self.parsed.files.iter().map(|f| f.first_row);
        if next {
            rows.find(|&row| row > self.cursor)
        } else {
            rows.rfind(|&row| row < self.cursor)
        }
    }
}

/// Which files of `parsed` carry a mark for the changes they have now.
pub(super) fn marked(marks: &HashMap<String, u64>, parsed: &Parsed) -> Vec<bool> {
    parsed
        .files
        .iter()
        .map(|f| marks.get(&f.path) == Some(&f.fingerprint))
        .collect()
}
