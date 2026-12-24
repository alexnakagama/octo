//! Where everything goes on screen.

use octo_protocol::{PaneId, Size};
use ratatui::layout::{Constraint, Layout, Rect};

use crate::app::{App, SIDEBAR_WIDTH};
use crate::split::{Divider, MIN_TILE};

/// Below this total width the sidebar shrinks to the rail to leave room for the
/// pane.
pub(super) const MIN_WIDTH_FOR_SIDEBAR: u16 = SIDEBAR_WIDTH + MIN_MAIN_WIDTH;
/// What a wider sidebar always leaves for the panes.
pub(super) const MIN_MAIN_WIDTH: u16 = 40;
pub(super) const RAIL_WIDTH: u16 = 5;
/// Below this total width there is no rail either.
const MIN_WIDTH_FOR_RAIL: u16 = RAIL_WIDTH + 40;

pub struct Areas {
    /// The workspace bar, when there is more than one workspace.
    pub bar: Option<Rect>,
    pub sidebar: Option<Rect>,
    /// The slim sidebar, drawn instead of `sidebar`, never along with it.
    pub rail: Option<Rect>,
    /// Where the tiles go.
    pub main: Rect,
    pub status: Rect,
}

impl Areas {
    /// The size of one pane when it fills `main` (header excluded): what new
    /// panes start with.
    pub fn term_size(&self) -> Size {
        Size::clamped(self.main.height.saturating_sub(1), self.main.width)
    }
}

/// `sidebar` is the width the full sidebar was given, or `None` for the rail.
pub fn layout(area: Rect, sidebar: Option<u16>, show_bar: bool) -> Areas {
    let bar_height = u16::from(show_bar && area.height > 2);
    let [bar, main, status] = Layout::vertical([
        Constraint::Length(bar_height),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(area);
    let split = |width: u16| -> [Rect; 2] {
        Layout::horizontal([Constraint::Length(width), Constraint::Min(1)]).areas(main)
    };
    let wanted = sidebar.filter(|_| main.width >= MIN_WIDTH_FOR_SIDEBAR);
    let (mut sidebar, mut rail, mut pane) = (None, None, main);
    if let Some(width) = wanted {
        let [s, p] = split(width.min(main.width - MIN_MAIN_WIDTH));
        (sidebar, pane) = (Some(s), p);
    } else if main.width >= MIN_WIDTH_FOR_RAIL {
        let [r, p] = split(RAIL_WIDTH);
        (rail, pane) = (Some(r), p);
    }
    Areas {
        bar: (bar_height > 0).then_some(bar),
        sidebar,
        rail,
        main: pane,
        status,
    }
}

/// The split layout in `main`, or `None` when only the focused pane is drawn:
/// zoomed, no tree, or too small to split (the tree comes back with room).
fn split_tiles(app: &App, main: Rect) -> Option<Vec<(PaneId, Rect)>> {
    if app.zoomed {
        return None;
    }
    let all = app.splits.as_ref()?.areas(main);
    all.iter()
        .all(|(_, r)| r.width >= MIN_TILE.0 && r.height >= MIN_TILE.1)
        .then_some(all)
}

/// The draggable dividers on screen in `main`.
pub fn divider_areas(app: &App, main: Rect) -> Vec<Divider> {
    match (split_tiles(app, main), &app.splits) {
        (Some(_), Some(tree)) => tree.dividers(main),
        _ => Vec::new(),
    }
}

/// What the divider at `rect` shows on row `y`, and whether it marks the
/// focused tile: a half block on that tile's side.
pub(super) fn divider_cell(rect: Rect, y: u16, focused: Option<Rect>) -> (&'static str, bool) {
    match focused.filter(|t| (t.top()..t.bottom()).contains(&y)) {
        Some(t) if t.right() == rect.left() => ("▌", true),
        Some(t) if t.left() == rect.right() => ("▐", true),
        _ => ("│", false),
    }
}

/// The panes to draw in `main`, each with its header row and terminal area.
pub fn tile_areas(app: &App, main: Rect) -> Vec<(PaneId, Rect, Rect)> {
    let Some(focus) = app.focused() else {
        return Vec::new();
    };
    let tiles = split_tiles(app, main).unwrap_or_else(|| vec![(focus, main)]);
    tiles
        .into_iter()
        .map(|(id, tile)| {
            let header = Rect::new(tile.x, tile.y, tile.width, tile.height.min(1));
            let term = Rect::new(
                tile.x,
                tile.y + header.height,
                tile.width,
                tile.height - header.height,
            );
            (id, header, term)
        })
        .collect()
}
