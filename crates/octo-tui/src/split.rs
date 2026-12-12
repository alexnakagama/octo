//! Manual split layout: a binary tree whose leaves are panes. Pure geometry
//! and tree edits; nothing here knows about the app or the terminal.

use octo_protocol::PaneId;
use ratatui::layout::Rect;

/// Smallest tile (cols, rows), header included.
pub const MIN_TILE: (u16, u16) = (20, 4);

const MIN_RATIO: u16 = 10;
const MAX_RATIO: u16 = 90;
/// Nominal area used to find neighbours by position.
const NOMINAL: Rect = Rect::new(0, 0, 1000, 1000);

/// How a split divides its area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    /// Side by side, with a one-column divider.
    Right,
    /// Stacked.
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

/// The draggable column between two side-by-side splits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Divider {
    /// Pre-order index of the split, as taken by [`Splits::set_ratio`].
    pub index: usize,
    pub rect: Rect,
    /// Area of the whole split, to turn a mouse position into a ratio.
    pub area: Rect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Leaf(PaneId),
    Split {
        dir: Dir,
        /// Percent of the area given to `a`.
        ratio: u16,
        a: Box<Node>,
        b: Box<Node>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Splits {
    root: Node,
}

fn clamp(ratio: u16) -> u16 {
    ratio.clamp(MIN_RATIO, MAX_RATIO)
}

/// Areas of the two children of a split over `area`, and the divider if any.
fn divide(dir: Dir, ratio: u16, area: Rect) -> (Rect, Option<Rect>, Rect) {
    match dir {
        Dir::Right => {
            let usable = area.width.saturating_sub(1);
            let wa = (u32::from(usable) * u32::from(ratio) / 100) as u16;
            let wb = usable - wa;
            let a = Rect::new(area.x, area.y, wa, area.height);
            let div = Rect::new(area.x + wa, area.y, 1.min(area.width), area.height);
            let b = Rect::new(area.x + wa + 1, area.y, wb, area.height);
            (a, Some(div), b)
        }
        Dir::Down => {
            let ha = (u32::from(area.height) * u32::from(ratio) / 100) as u16;
            let a = Rect::new(area.x, area.y, area.width, ha);
            let b = Rect::new(area.x, area.y + ha, area.width, area.height - ha);
            (a, None, b)
        }
    }
}

impl Node {
    fn contains(&self, id: PaneId) -> bool {
        match self {
            Node::Leaf(p) => *p == id,
            Node::Split { a, b, .. } => a.contains(id) || b.contains(id),
        }
    }

    fn leaves(&self, out: &mut Vec<PaneId>) {
        match self {
            Node::Leaf(p) => out.push(*p),
            Node::Split { a, b, .. } => {
                a.leaves(out);
                b.leaves(out);
            }
        }
    }

    fn first_leaf(&self) -> PaneId {
        match self {
            Node::Leaf(p) => *p,
            Node::Split { a, .. } => a.first_leaf(),
        }
    }

    fn replace(&mut self, old: PaneId, new: PaneId) -> bool {
        match self {
            Node::Leaf(p) if *p == old => {
                *p = new;
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.replace(old, new) || b.replace(old, new),
        }
    }

    fn split(&mut self, at: PaneId, d: Dir, new: PaneId) -> bool {
        match self {
            Node::Leaf(p) if *p == at => {
                let old = Node::Leaf(*p);
                *self = Node::Split {
                    dir: d,
                    ratio: 50,
                    a: Box::new(old),
                    b: Box::new(Node::Leaf(new)),
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.split(at, d, new) || b.split(at, d, new),
        }
    }

    /// Removes leaf `id`; the sibling takes the parent's place. Returns the
    /// pane to focus. The caller handles a root that is the leaf itself.
    fn remove(&mut self, id: PaneId) -> Option<PaneId> {
        let Node::Split { a, b, .. } = self else {
            return None;
        };
        let keep = if matches!(**a, Node::Leaf(p) if p == id) {
            Some(std::mem::replace(&mut **b, Node::Leaf(id)))
        } else if matches!(**b, Node::Leaf(p) if p == id) {
            Some(std::mem::replace(&mut **a, Node::Leaf(id)))
        } else {
            None
        };
        if let Some(sibling) = keep {
            let focus = sibling.first_leaf();
            *self = sibling;
            return Some(focus);
        }
        a.remove(id).or_else(|| b.remove(id))
    }

    fn areas(&self, area: Rect, out: &mut Vec<(PaneId, Rect)>) {
        match self {
            Node::Leaf(p) => out.push((*p, area)),
            Node::Split { dir, ratio, a, b } => {
                let (ra, _, rb) = divide(*dir, *ratio, area);
                a.areas(ra, out);
                b.areas(rb, out);
            }
        }
    }

    fn dividers(&self, area: Rect, next: &mut usize, out: &mut Vec<Divider>) {
        let Node::Split { dir, ratio, a, b } = self else {
            return;
        };
        let index = *next;
        *next += 1;
        let (ra, div, rb) = divide(*dir, *ratio, area);
        if let Some(rect) = div {
            out.push(Divider { index, rect, area });
        }
        a.dividers(ra, next, out);
        b.dividers(rb, next, out);
    }

    fn set_ratio(&mut self, target: usize, next: &mut usize, ratio: u16) -> bool {
        let Node::Split { ratio: r, a, b, .. } = self else {
            return false;
        };
        let index = *next;
        *next += 1;
        if index == target {
            *r = clamp(ratio);
            return true;
        }
        a.set_ratio(target, next, ratio) || b.set_ratio(target, next, ratio)
    }

    /// Grows `id` toward `side` by moving the nearest matching edge.
    /// Returns whether an edge was found.
    fn resize(&mut self, id: PaneId, side: Side, by: u16) -> bool {
        let Node::Split { dir, ratio, a, b } = self else {
            return false;
        };
        let in_a = a.contains(id);
        let in_b = b.contains(id);
        if !in_a && !in_b {
            return false;
        }
        // Deeper edges win.
        let child = if in_a { a } else { b };
        if child.resize(id, side, by) {
            return true;
        }
        let grow = match (*dir, side, in_a) {
            (Dir::Right, Side::Right, true) | (Dir::Down, Side::Down, true) => true,
            (Dir::Right, Side::Left, false) | (Dir::Down, Side::Up, false) => false,
            _ => return false,
        };
        *ratio = clamp(if grow {
            ratio.saturating_add(by)
        } else {
            ratio.saturating_sub(by)
        });
        true
    }
}

impl Splits {
    pub fn new(pane: PaneId) -> Self {
        Self {
            root: Node::Leaf(pane),
        }
    }

    /// Leaves in reading order (left/top first).
    pub fn leaves(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.root.leaves(&mut out);
        out
    }

    pub fn contains(&self, id: PaneId) -> bool {
        self.root.contains(id)
    }

    /// Puts `new` in the leaf of `old`.
    pub fn replace(&mut self, old: PaneId, new: PaneId) -> bool {
        self.root.replace(old, new)
    }

    /// Splits the leaf `at`: it keeps the first half, `new` takes the other.
    /// Refuses when `new` is already a leaf.
    pub fn split(&mut self, at: PaneId, dir: Dir, new: PaneId) -> bool {
        if self.contains(new) {
            return false;
        }
        self.root.split(at, dir, new)
    }

    /// Removes a leaf. Returns what is left (none if it was the last leaf)
    /// and the sibling to focus.
    pub fn remove(mut self, id: PaneId) -> (Option<Splits>, Option<PaneId>) {
        if self.root == Node::Leaf(id) {
            return (None, None);
        }
        let focus = self.root.remove(id);
        (Some(self), focus)
    }

    pub fn areas(&self, area: Rect) -> Vec<(PaneId, Rect)> {
        let mut out = Vec::new();
        self.root.areas(area, &mut out);
        out
    }

    pub fn dividers(&self, area: Rect) -> Vec<Divider> {
        let mut out = Vec::new();
        self.root.dividers(area, &mut 0, &mut out);
        out
    }

    /// The pane next to `id` on `side`, the one sharing the longest border.
    pub fn neighbour(&self, id: PaneId, side: Side) -> Option<PaneId> {
        let areas = self.areas(NOMINAL);
        let me = areas.iter().find(|(p, _)| *p == id)?.1;
        let overlap = |a0: u16, a1: u16, b0: u16, b1: u16| a1.min(b1).saturating_sub(a0.max(b0));
        areas
            .iter()
            .filter(|(p, _)| *p != id)
            .filter_map(|&(p, r)| {
                let (adjacent, shared) = match side {
                    Side::Right => (
                        r.x >= me.right() && r.x <= me.right() + 1,
                        overlap(me.y, me.bottom(), r.y, r.bottom()),
                    ),
                    Side::Left => (
                        r.right() <= me.x && r.right() + 1 >= me.x,
                        overlap(me.y, me.bottom(), r.y, r.bottom()),
                    ),
                    Side::Down => (
                        r.y == me.bottom(),
                        overlap(me.x, me.right(), r.x, r.right()),
                    ),
                    Side::Up => (
                        r.bottom() == me.y,
                        overlap(me.x, me.right(), r.x, r.right()),
                    ),
                };
                (adjacent && shared > 0).then_some((p, shared))
            })
            .reduce(|best, c| if c.1 > best.1 { c } else { best })
            .map(|(p, _)| p)
    }

    /// Grows `id` toward `side` by `by` percent, if it has an edge there.
    pub fn resize(&mut self, id: PaneId, side: Side, by: u16) {
        self.root.resize(id, side, by);
    }

    /// Sets the ratio of the split with pre-order `index`.
    pub fn set_ratio(&mut self, index: usize, ratio: u16) {
        self.root.set_ratio(index, &mut 0, ratio);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(2, 1, 101, 40);

    fn p(n: u32) -> PaneId {
        PaneId(n)
    }

    /// 1 | (2 over 3)
    fn three() -> Splits {
        let mut s = Splits::new(p(1));
        assert!(s.split(p(1), Dir::Right, p(2)));
        assert!(s.split(p(2), Dir::Down, p(3)));
        s
    }

    /// Every cell of `area` is covered exactly once by tiles and dividers.
    fn assert_covers(s: &Splits, area: Rect) {
        let mut grid = vec![0u8; usize::from(area.width) * usize::from(area.height)];
        let rects = s
            .areas(area)
            .into_iter()
            .map(|(_, r)| r)
            .chain(s.dividers(area).into_iter().map(|d| d.rect));
        for r in rects {
            assert!(area.contains((r.x, r.y).into()) || r.area() == 0);
            for y in r.y..r.bottom() {
                for x in r.x..r.right() {
                    let i =
                        usize::from(y - area.y) * usize::from(area.width) + usize::from(x - area.x);
                    grid[i] += 1;
                }
            }
        }
        assert!(grid.iter().all(|&c| c == 1), "gap or overlap in {s:?}");
    }

    #[test]
    fn single_leaf_fills_the_area() {
        let s = Splits::new(p(1));
        assert_eq!(s.areas(AREA), vec![(p(1), AREA)]);
        assert!(s.dividers(AREA).is_empty());
    }

    #[test]
    fn areas_and_dividers_cover_without_gaps() {
        let mut s = three();
        assert_covers(&s, AREA);
        s.split(p(3), Dir::Right, p(4));
        s.split(p(1), Dir::Down, p(5));
        assert_covers(&s, AREA);
        for w in [3, 4, 21, 100] {
            assert_covers(&s, Rect::new(0, 0, w, 17));
        }
        s.set_ratio(0, 33);
        assert_covers(&s, AREA);
    }

    #[test]
    fn right_split_has_one_column_divider() {
        let s = three();
        let d = s.dividers(AREA);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].index, 0);
        assert_eq!(d[0].rect.width, 1);
        assert_eq!(d[0].rect.height, AREA.height);
        assert_eq!(d[0].area, AREA);
    }

    #[test]
    fn split_refuses_duplicates_and_unknown_panes() {
        let mut s = three();
        assert!(!s.split(p(1), Dir::Down, p(3)));
        assert!(!s.split(p(9), Dir::Down, p(4)));
        assert_eq!(s.leaves(), vec![p(1), p(2), p(3)]);
    }

    #[test]
    fn replace_swaps_a_leaf() {
        let mut s = three();
        assert!(s.replace(p(2), p(7)));
        assert!(!s.replace(p(2), p(8)));
        assert_eq!(s.leaves(), vec![p(1), p(7), p(3)]);
        assert!(s.contains(p(7)) && !s.contains(p(2)));
    }

    #[test]
    fn remove_collapses_to_the_sibling() {
        let (rest, focus) = three().remove(p(2));
        assert_eq!(focus, Some(p(3)));
        assert_eq!(rest.unwrap().leaves(), vec![p(1), p(3)]);

        let (rest, focus) = three().remove(p(1));
        assert_eq!(focus, Some(p(2)));
        let rest = rest.unwrap();
        assert_eq!(rest.leaves(), vec![p(2), p(3)]);
        assert_covers(&rest, AREA);
    }

    #[test]
    fn remove_last_leaf_and_unknown_pane() {
        assert_eq!(Splits::new(p(1)).remove(p(1)), (None, None));
        let (rest, focus) = three().remove(p(9));
        assert_eq!((rest.unwrap().leaves().len(), focus), (3, None));
    }

    #[test]
    fn neighbours_follow_the_geometry() {
        let s = three();
        assert_eq!(s.neighbour(p(1), Side::Right), Some(p(2)));
        assert_eq!(s.neighbour(p(2), Side::Left), Some(p(1)));
        assert_eq!(s.neighbour(p(3), Side::Left), Some(p(1)));
        assert_eq!(s.neighbour(p(2), Side::Down), Some(p(3)));
        assert_eq!(s.neighbour(p(3), Side::Up), Some(p(2)));
        assert_eq!(s.neighbour(p(1), Side::Left), None);
        assert_eq!(s.neighbour(p(1), Side::Up), None);
        assert_eq!(s.neighbour(p(3), Side::Right), None);
    }

    fn width_of(s: &Splits, id: PaneId) -> u16 {
        s.areas(AREA)
            .iter()
            .find(|(p, _)| *p == id)
            .unwrap()
            .1
            .width
    }

    #[test]
    fn resize_moves_the_nearest_edge() {
        let mut s = three();
        let before = width_of(&s, p(1));
        s.resize(p(1), Side::Right, 5);
        assert!(width_of(&s, p(1)) > before);
        s.resize(p(2), Side::Left, 5);
        assert_eq!(width_of(&s, p(1)), before);
        // No edge on that side: nothing changes.
        let snapshot = s.clone();
        s.resize(p(1), Side::Left, 5);
        s.resize(p(3), Side::Down, 5);
        assert_eq!(s, snapshot);
    }

    #[test]
    fn resize_stacked_uses_the_horizontal_edge() {
        let mut s = three();
        let h = |s: &Splits| {
            s.areas(AREA)
                .iter()
                .find(|(q, _)| *q == p(2))
                .unwrap()
                .1
                .height
        };
        let before = h(&s);
        s.resize(p(2), Side::Down, 10);
        assert!(h(&s) > before);
    }

    #[test]
    fn ratios_are_clamped() {
        let mut s = three();
        s.set_ratio(0, 0);
        assert!(width_of(&s, p(1)) >= 9);
        s.set_ratio(0, 100);
        assert!(width_of(&s, p(1)) <= 91);
        for _ in 0..30 {
            s.resize(p(1), Side::Right, 5);
        }
        assert!(width_of(&s, p(2)) >= 9);
        // Out-of-range index is ignored.
        let snapshot = s.clone();
        s.set_ratio(99, 50);
        assert_eq!(s, snapshot);
    }
}
