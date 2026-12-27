//! What is under the pointer.

use octo_protocol::{PaneId, WorkspaceId};
use ratatui::layout::Rect;
use ratatui::widgets::Block;

use super::board_view::{BoardRow, board_area, board_cards, board_list};
use super::dialogs::menu_area;
use super::diff_panel::{FileRow, diff_areas, file_rows};
use super::digest::files_area;
use super::help_screen::help_area;
use super::layout::{MIN_MAIN_WIDTH, MIN_WIDTH_FOR_SIDEBAR};
use super::layout::{divider_areas, layout, tile_areas};
use super::navigator::navigator_scroll;
use super::overview::{overview_area, overview_grid};
use super::palette_menu::{palette_area, palette_parts, palette_scroll};
use super::rail::{RailRow, rail_rows};
use super::sidebar::{SidebarRow, sidebar_block, sidebar_rows};
use super::theme_menu::{theme_area, theme_offset, theme_rows};
use super::toasts::toast_areas;
use super::workspace_bar::bar_entries;
use crate::app::{App, Mode, NavRow, SIDEBAR_MAX};
use crate::palette::{PaletteLine, PaletteRow};

/// What is under a mouse position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// An entry of the workspace bar.
    Workspace(WorkspaceId),
    Sidebar(PaneId),
    /// The right edge of the sidebar or the rail; `max` is the widest it can
    /// be dragged to on this screen.
    SidebarEdge {
        max: u16,
    },
    Header(PaneId),
    /// A pane's terminal area; `col`/`row` are relative to it.
    Term {
        pane: PaneId,
        col: u16,
        row: u16,
    },
    /// The divider between two side-by-side splits; `index` and `area` as in
    /// [`Divider`].
    Divider {
        index: usize,
        area: Rect,
    },
    /// The diff view drawn over the focused pane.
    Diff,
    /// A file in the diff's panel, indexing the files of the diff.
    DiffFile(usize),
    /// A card or list row of the overview, indexing [`App::overview_order`].
    OverviewRow(usize),
    /// Outside every card, or the list, while the overview is open.
    OverviewOutside,
    NavigatorRow(NavRow),
    /// Outside the navigator, while it is open.
    NavigatorOutside,
    /// An entry of the open menu, indexing [`App::menu_items`].
    MenuItem(usize),
    /// Outside the menu, while it is open.
    MenuOutside,
    /// A theme in the theme picker, indexing [`App::themes`].
    ThemeRow(usize),
    /// Outside the theme picker, while it is open.
    ThemeOutside,
    PaletteRow(PaletteRow),
    /// Outside the palette, while it is open.
    PaletteOutside,
    /// Outside the help screen, while it is open.
    HelpOutside,
    /// Outside the file view, while it is open.
    FilesOutside,
    /// A card, or list row, of the board.
    BoardCard(PaneId),
    /// Above the status line but on no card, while the board is open.
    BoardOutside,
    /// A toast, indexing [`App::toasts`].
    Toast(usize),
}

/// What `draw` put at (`col`, `row`) on a `screen`-sized frame, from the same
/// layout helpers it uses.
pub fn hit(app: &App, screen: Rect, col: u16, row: u16) -> Option<Target> {
    let pos = ratatui::layout::Position::new(col, row);
    if let Mode::Overview { selected } = app.mode {
        if let Some(grid) = overview_grid(app, screen) {
            let card = grid.cards(selected).into_iter().find(|c| c.1.contains(pos));
            return Some(card.map_or(Target::OverviewOutside, |(i, _)| Target::OverviewRow(i)));
        }
        let area = overview_area(screen, app.overview_order().len().max(1));
        if !area.contains(pos) {
            return Some(Target::OverviewOutside);
        }
        let inner = Block::bordered().inner(area);
        return inner
            .contains(pos)
            .then(|| Target::OverviewRow(usize::from(row - inner.y)));
    }
    if let Mode::Navigator { selected } = app.mode {
        let rows = app.navigator_rows();
        let area = overview_area(screen, rows.len());
        if !area.contains(pos) {
            return Some(Target::NavigatorOutside);
        }
        let inner = Block::bordered().inner(area);
        if !inner.contains(pos) {
            return None;
        }
        let (_, offset) = navigator_scroll(&rows, selected, inner.height);
        return rows
            .get(offset + usize::from(row - inner.y))
            .map(|&r| Target::NavigatorRow(r));
    }
    if let Mode::Menu { on, .. } = app.mode {
        let Some(area) = menu_area(app, screen, on) else {
            return Some(Target::MenuOutside);
        };
        if !area.contains(pos) {
            return Some(Target::MenuOutside);
        }
        let inner = Block::bordered().inner(area);
        return inner
            .contains(pos)
            .then(|| Target::MenuItem(usize::from(row - inner.y)));
    }
    if let Mode::ThemePick { selected } = app.mode {
        let area = theme_area(app, screen);
        if !area.contains(pos) {
            return Some(Target::ThemeOutside);
        }
        let inner = Block::bordered().inner(area);
        if !inner.contains(pos) {
            return None;
        }
        let rows = theme_rows(app);
        let at = theme_offset(&rows, selected, inner.height) + usize::from(row - inner.y);
        return rows.get(at).copied().flatten().map(Target::ThemeRow);
    }
    if let Mode::Board { selected } = app.mode {
        let area = board_area(app, screen);
        if !area.contains(pos) {
            return None;
        }
        let card = match board_cards(app, area, selected) {
            Some(cards) => cards
                .into_iter()
                .find_map(|(id, card)| card.contains(pos).then_some(id)),
            None => board_list(app, area, selected)
                .into_iter()
                .find_map(|(row, line)| match row {
                    BoardRow::Card(id) if line.contains(pos) => Some(id),
                    _ => None,
                }),
        };
        return Some(card.map_or(Target::BoardOutside, Target::BoardCard));
    }
    if let Mode::Files { .. } = app.mode {
        let area = files_area(screen, &app.file_rows());
        return (!area.contains(pos)).then_some(Target::FilesOutside);
    }
    if let Mode::Help { .. } = app.mode {
        return (!help_area(screen).contains(pos)).then_some(Target::HelpOutside);
    }
    if let Mode::Palette { selected } = app.mode {
        let area = palette_area(screen);
        if !area.contains(pos) {
            return Some(Target::PaletteOutside);
        }
        let (_, list) = palette_parts(area);
        if !list.contains(pos) {
            return None;
        }
        let lines = app.palette_lines();
        let (_, offset) = palette_scroll(&lines, selected, list.height);
        return match lines.get(offset + usize::from(row - list.y)) {
            Some(&PaletteLine::Row(r)) => Some(Target::PaletteRow(r)),
            _ => None,
        };
    }
    let areas = layout(screen, app.sidebar_cols(), app.show_bar());
    // Toasts are drawn over everything, so nothing under them can be hit.
    if app.mode == Mode::Normal
        && let Some((i, _)) = toast_areas(app, areas.main)
            .into_iter()
            .find(|(_, r)| r.contains(pos))
    {
        return Some(Target::Toast(i));
    }
    if let Some(bar) = areas.bar
        && bar.contains(pos)
    {
        return bar_entries(app, bar)
            .into_iter()
            .find(|(_, r)| r.contains(pos))
            .map(|(id, _)| Target::Workspace(id));
    }
    if screen.width >= MIN_WIDTH_FOR_SIDEBAR
        && let Some(side) = areas.sidebar.or(areas.rail)
        && side.contains(pos)
        && pos.x + 1 == side.right()
    {
        let max = SIDEBAR_MAX.min(screen.width - MIN_MAIN_WIDTH);
        return Some(Target::SidebarEdge { max });
    }
    if let Some(sidebar) = areas.sidebar {
        let inner = sidebar_block().inner(sidebar);
        if let Some((SidebarRow::Pane(id) | SidebarRow::Subagents(id), _)) =
            sidebar_rows(app, inner)
                .into_iter()
                .find(|(_, r)| r.contains(pos))
        {
            return Some(Target::Sidebar(id));
        }
    }
    if let Some(rail) = areas.rail {
        let inner = sidebar_block().inner(rail);
        if let Some((RailRow::Pane(id), _)) = rail_rows(app, inner)
            .into_iter()
            .find(|(_, r)| r.contains(pos))
        {
            return Some(Target::Sidebar(id));
        }
    }
    if let Some(d) = divider_areas(app, areas.main)
        .into_iter()
        .find(|d| d.rect.contains(pos))
    {
        return Some(Target::Divider {
            index: d.index,
            area: d.area,
        });
    }
    for (id, header, term) in tile_areas(app, areas.main) {
        if header.contains(pos) {
            return Some(Target::Header(id));
        }
        if term.contains(pos) {
            if app.focused() == Some(id)
                && let Some(diff) = &app.diff
            {
                let (panel, _) = diff_areas(app, diff, term);
                let rows = panel.map_or_else(Vec::new, |p| file_rows(diff, p));
                let file = rows.into_iter().find_map(|(row, rect)| match row {
                    FileRow::File(i) if rect.contains(pos) => Some(i),
                    _ => None,
                });
                return Some(file.map_or(Target::Diff, Target::DiffFile));
            }
            return Some(Target::Term {
                pane: id,
                col: col - term.x,
                row: row - term.y,
            });
        }
    }
    None
}
