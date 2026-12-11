//! Automatic tile grid: a pure function from an area and a tile count to
//! the rectangles of the tiles.

use ratatui::layout::Rect;

/// Smallest tile (cols, rows), header included.
pub const MIN_TILE: (u16, u16) = (20, 4);

/// Number of columns for `n` tiles: ⌈√n⌉.
fn columns(n: usize) -> usize {
    let mut c = 1;
    while c * c < n {
        c += 1;
    }
    c
}

/// The most tiles, up to `wanted`, that all meet `MIN_TILE` in `area`.
/// At least 1, even when the area is too small for one.
pub fn fit(area: Rect, wanted: usize) -> usize {
    (1..=wanted.max(1))
        .rev()
        .find(|&n| {
            tiles(area, n)
                .iter()
                .all(|r| r.width >= MIN_TILE.0 && r.height >= MIN_TILE.1)
        })
        .unwrap_or(1)
}

/// Splits `len` into `parts` pieces; the remainder goes to the last one.
fn split(len: u16, parts: usize) -> Vec<u16> {
    let parts = parts.max(1);
    let base = len / parts as u16;
    let rem = len - base * parts as u16;
    (0..parts)
        .map(|i| if i + 1 == parts { base + rem } else { base })
        .collect()
}

/// Lays out `n` tiles: ⌈√n⌉ columns, rows filled left to right, the last
/// row stretched across the full width. No gaps.
pub fn tiles(area: Rect, n: usize) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let cols = columns(n);
    let rows = n.div_ceil(cols);
    let heights = split(area.height, rows);
    let mut out = Vec::with_capacity(n);
    let mut y = area.y;
    for (row, h) in heights.into_iter().enumerate() {
        let in_row = if row + 1 == rows {
            n - cols * (rows - 1)
        } else {
            cols
        };
        let mut x = area.x;
        for w in split(area.width, in_row) {
            out.push(Rect::new(x, y, w, h));
            x += w;
        }
        y += h;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0, 0, 100, 40);

    #[test]
    fn one_tile_fills_the_area() {
        assert_eq!(tiles(AREA, 1), vec![AREA]);
    }

    #[test]
    fn two_tiles_side_by_side() {
        assert_eq!(
            tiles(AREA, 2),
            vec![Rect::new(0, 0, 50, 40), Rect::new(50, 0, 50, 40)]
        );
    }

    #[test]
    fn three_tiles_stretch_the_last_row() {
        assert_eq!(
            tiles(AREA, 3),
            vec![
                Rect::new(0, 0, 50, 20),
                Rect::new(50, 0, 50, 20),
                Rect::new(0, 20, 100, 20),
            ]
        );
    }

    #[test]
    fn remainder_goes_to_the_last_column_and_row() {
        let t = tiles(Rect::new(2, 1, 101, 41), 4);
        assert_eq!(t[0], Rect::new(2, 1, 50, 20));
        assert_eq!(t[1], Rect::new(52, 1, 51, 20));
        assert_eq!(t[2], Rect::new(2, 21, 50, 21));
        assert_eq!(t[3], Rect::new(52, 21, 51, 21));
    }

    #[test]
    fn tiles_cover_the_area_without_gaps() {
        for n in 1..=9 {
            let t = tiles(Rect::new(3, 2, 97, 37), n);
            assert_eq!(t.len(), n);
            let area: u32 = t.iter().map(|r| r.width as u32 * r.height as u32).sum();
            assert_eq!(area, 97 * 37, "n = {n}");
        }
    }

    #[test]
    fn fit_shrinks_to_what_meets_the_minimum() {
        assert_eq!(fit(AREA, 4), 4);
        // 30 cols: two columns of 15 are too narrow.
        assert_eq!(fit(Rect::new(0, 0, 30, 40), 4), 1);
        // 100x7: a second row would be 3 rows tall.
        assert_eq!(fit(Rect::new(0, 0, 100, 7), 4), 2);
        assert_eq!(fit(Rect::new(0, 0, 5, 2), 4), 1);
        assert_eq!(fit(AREA, 0), 1);
    }
}
