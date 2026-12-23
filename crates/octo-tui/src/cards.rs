//! The agent cards of the overview: where they go and which rows of a screen
//! they show.

use ratatui::layout::Rect;

/// Smallest card worth drawing, border included.
const MIN_WIDTH: u16 = 36;
const MIN_HEIGHT: u16 = 7;

/// `n` cards of equal size filling an area, scrolled by whole rows when they
/// don't all fit.
#[derive(Debug)]
pub struct Grid {
    area: Rect,
    n: usize,
    cols: usize,
    /// Rows of cards on screen at once.
    rows: usize,
}

impl Grid {
    /// `None` when there is nothing to show or not even one card fits.
    pub fn new(area: Rect, n: usize) -> Option<Grid> {
        let max_cols = usize::from(area.width / MIN_WIDTH).min(n);
        let max_rows = usize::from(area.height / MIN_HEIGHT);
        if max_cols == 0 || max_rows == 0 {
            return None;
        }
        // As square as the width allows, then wider until the rows fit.
        let root = n.isqrt();
        let square = if root * root < n { root + 1 } else { root };
        let mut cols = square.min(max_cols);
        while cols < max_cols && n.div_ceil(cols) > max_rows {
            cols += 1;
        }
        Some(Grid {
            area,
            n,
            cols,
            rows: n.div_ceil(cols).min(max_rows),
        })
    }

    /// Like [`Grid::new`], but no card is larger than `max_w` × `max_h`; what
    /// that leaves over is split around the grid.
    pub fn capped(area: Rect, n: usize, max_w: u16, max_h: u16) -> Option<Grid> {
        let mut grid = Grid::new(area, n)?;
        let shrink = |len: u16, parts: usize, max: u16| {
            // At most `len`, so it fits back into a `u16`.
            len.min(u16::try_from(parts).unwrap_or(u16::MAX).saturating_mul(max))
        };
        let width = shrink(area.width, grid.cols, max_w);
        let height = shrink(area.height, grid.rows, max_h);
        grid.area = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        Some(grid)
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    /// The cards on screen as (index, rect); `selected` is always one of them.
    pub fn cards(&self, selected: usize) -> Vec<(usize, Rect)> {
        let selected_row = selected.min(self.n - 1) / self.cols;
        let top = selected_row.saturating_sub(self.rows - 1);
        let first = top * self.cols;
        let last = self.n.min(first + self.rows * self.cols);
        (first..last)
            .map(|i| {
                let (x, width) = span(self.area.width, i % self.cols, self.cols);
                let (y, height) = span(self.area.height, (i - first) / self.cols, self.rows);
                let rect = Rect::new(self.area.x + x, self.area.y + y, width, height);
                (i, rect)
            })
            .collect()
    }
}

/// Start and length of part `i` of `len` cut into `parts` near-equal parts.
fn span(len: u16, i: usize, parts: usize) -> (u16, u16) {
    // At most `len`, so it fits back into a `u16`.
    let edge = |i: usize| (usize::from(len) * i / parts) as u16;
    (edge(i), edge(i + 1) - edge(i))
}

/// Characters an agent's input line starts with.
const PROMPTS: [char; 3] = ['>', '❯', '›'];

/// The screen rows worth showing in `height` lines, top down: the last ones,
/// with runs of blank rows collapsed and the agent's input box cut off.
pub fn preview_rows(screen: &vt100::Screen, height: u16) -> Vec<u16> {
    let (_, cols) = screen.size();
    let text: Vec<String> = screen.rows(0, cols.get()).collect();
    let end = input_box(&text).unwrap_or(text.len());

    let mut useful: Vec<u16> = Vec::new();
    let mut blank = false;
    for (row, line) in (0u16..).zip(&text[..end]) {
        let was_blank = std::mem::replace(&mut blank, line.trim().is_empty());
        if !(blank && was_blank) {
            useful.push(row);
        }
    }
    while useful
        .last()
        .is_some_and(|&row| text[usize::from(row)].trim().is_empty())
    {
        useful.pop();
    }
    let skip = useful.len().saturating_sub(usize::from(height));
    useful.split_off(skip)
}

/// The top rule of the lowest input box on the screen. It must err towards
/// finding none: what is below the box is hidden with it.
fn input_box(rows: &[String]) -> Option<usize> {
    let rules: Vec<usize> = (0..rows.len()).filter(|&i| is_rule(&rows[i])).collect();
    rules
        .windows(2)
        .rev()
        .find(|pair| {
            rows[pair[0] + 1..pair[1]]
                .iter()
                .find(|row| !row.trim().is_empty())
                .is_some_and(|row| is_input(row))
        })
        .map(|pair| pair[0])
}

/// Whether the row is mostly a horizontal line.
fn is_rule(row: &str) -> bool {
    let row = row.trim();
    let line = row.chars().filter(|&c| c == '─').count();
    line * 2 > row.chars().count()
}

/// Whether the row is a prompt for text, not a numbered choice (`❯ 1. Yes`).
fn is_input(row: &str) -> bool {
    let row = row.trim_start_matches(|c: char| c == '│' || c.is_whitespace());
    let Some(typed) = row.strip_prefix(PROMPTS) else {
        return false;
    };
    let typed = typed.trim_start();
    let after = typed.trim_start_matches(|c: char| c.is_ascii_digit());
    after.len() == typed.len() || !after.starts_with('.')
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use super::*;

    const RULE: &str = "────────────────────";

    fn preview(lines: &[&str], height: u16) -> Vec<u16> {
        let rows = NonZeroU16::new(12).unwrap();
        let cols = NonZeroU16::new(20).unwrap();
        let mut p = vt100::Parser::new(rows, cols, 0);
        p.process(lines.join("\r\n").as_bytes());
        preview_rows(p.screen(), height)
    }

    #[test]
    fn keeps_the_last_useful_rows() {
        assert!(preview(&[], 5).is_empty());
        assert_eq!(preview(&["a", "b", "c"], 2), [1, 2]);
        assert_eq!(preview(&["a", "b"], 0), [0u16; 0]);
    }

    #[test]
    fn collapses_blank_runs() {
        assert_eq!(preview(&["a", "", "", "", "b", "", ""], 9), [0, 1, 4]);
    }

    #[test]
    fn cuts_the_input_box_and_what_is_below() {
        let claude = ["done", "", RULE, "❯ fix the bug", RULE, "? for shortcuts"];
        assert_eq!(preview(&claude, 9), [0]);
        let boxed = [
            "done",
            "╭──────────────────╮",
            "│ >                │",
            "╰──────────────────╯",
        ];
        assert_eq!(preview(&boxed, 9), [0]);
    }

    #[test]
    fn keeps_a_permission_prompt() {
        let prompt = ["Run ls?", RULE, "❯ 1. Yes", "  2. No", RULE];
        assert_eq!(preview(&prompt, 9), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn keeps_what_is_under_a_lone_rule() {
        assert_eq!(preview(&["a", RULE, "> quoted"], 9), [0, 1, 2]);
    }

    /// The cards of a grid, checked to be whole, inside and apart.
    fn laid_out(area: Rect, n: usize, selected: usize) -> (usize, Vec<(usize, Rect)>) {
        let grid = Grid::new(area, n).unwrap();
        let cards = grid.cards(selected);
        assert!(cards.iter().any(|&(i, _)| i == selected));
        for (k, &(_, a)) in cards.iter().enumerate() {
            assert!(a.width >= MIN_WIDTH && a.height >= MIN_HEIGHT);
            assert_eq!(area.intersection(a), a);
            assert!(cards[k + 1..].iter().all(|&(_, b)| !a.intersects(b)));
        }
        (grid.cols(), cards)
    }

    #[test]
    fn lays_out_a_near_square_grid() {
        let area = Rect::new(2, 1, 121, 30);
        assert_eq!(laid_out(area, 1, 0), (1, vec![(0, area)]));
        let (cols, cards) = laid_out(area, 4, 3);
        assert_eq!((cols, cards.len()), (2, 4));
        let (cols, cards) = laid_out(area, 5, 0);
        assert_eq!((cols, cards.len()), (3, 5));
    }

    #[test]
    fn adds_columns_when_rows_do_not_fit() {
        let (cols, cards) = laid_out(Rect::new(0, 0, 150, 14), 7, 0);
        assert_eq!((cols, cards.len()), (4, 7));
    }

    #[test]
    fn scrolls_by_rows_to_the_selection() {
        let area = Rect::new(0, 0, 80, 15);
        let shown = |selected| {
            let (_, cards) = laid_out(area, 11, selected);
            cards.iter().map(|&(i, _)| i).collect::<Vec<_>>()
        };
        assert_eq!(shown(0), [0, 1, 2, 3]);
        assert_eq!(shown(3), [0, 1, 2, 3]);
        assert_eq!(shown(4), [2, 3, 4, 5]);
        assert_eq!(shown(10), [8, 9, 10]);
    }

    #[test]
    fn capped_grid_is_centred() {
        let area = Rect::new(2, 1, 200, 50);
        let cards = Grid::capped(area, 2, 60, 16).unwrap().cards(0);
        assert_eq!(
            cards,
            [
                (0, Rect::new(42, 18, 60, 16)),
                (1, Rect::new(102, 18, 60, 16))
            ]
        );
        // Already under the cap: same as an uncapped grid.
        let small = Rect::new(0, 0, 80, 15);
        assert_eq!(
            Grid::capped(small, 4, 60, 16).unwrap().cards(0),
            Grid::new(small, 4).unwrap().cards(0)
        );
    }

    #[test]
    fn needs_room_for_one_card() {
        assert!(Grid::new(Rect::new(0, 0, 35, 30), 1).is_none());
        assert!(Grid::new(Rect::new(0, 0, 80, 6), 1).is_none());
        assert!(Grid::new(Rect::new(0, 0, 80, 30), 0).is_none());
        assert!(Grid::new(Rect::new(0, 0, 36, 7), 9).is_some());
    }
}
