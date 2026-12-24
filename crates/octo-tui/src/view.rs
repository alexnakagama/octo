//! Layout and drawing. Reads [`App`]; never mutates it.

mod board_view;
mod dialogs;
mod diff_panel;
mod digest;
mod help_screen;
mod hit;
mod labels;
mod layout;
mod navigator;
mod overview;
mod palette_menu;
mod pane;
mod phone_view;
mod prefix_menu;
mod previews;
mod rail;
mod sidebar;
mod spawn_dialog;
#[cfg(test)]
mod tests;
mod text;
mod theme_menu;
mod toasts;
mod welcome;
mod workspace_bar;

pub use dialogs::{confirm_keys, confirm_text};
pub use diff_panel::diff_areas;
pub use help_screen::help_bounds;
pub use hit::{Target, hit};
pub use labels::{pr_label, state_glyph};
pub use layout::{layout, tile_areas};
pub use overview::{overview_cols, overview_grid, reply_keys};
pub use pane::shows_exit_card;
pub use previews::pr_preview_size;
pub use text::{hints, printable, truncate, truncate_start, width};

use board_view::draw_board;
use dialogs::{draw_confirm, draw_input_dialog, draw_menu, rename_target, renames_in_place};
use digest::{draw_away, draw_files};
use help_screen::draw_help;
use layout::{divider_areas, divider_cell};
use navigator::draw_navigator;
use overview::draw_overview;
use palette_menu::{draw_issues, draw_palette};
use pane::draw_pane;
use phone_view::{draw_phone_devices, draw_phone_view};
use prefix_menu::draw_prefix_menu;
use previews::{draw_catch_up, draw_pr_preview};
use rail::draw_rail;
use sidebar::draw_sidebar;
use spawn_dialog::{draw_spawn_dialog, draw_split_menu};
use theme_menu::draw_theme_menu;
use toasts::draw_toasts;
use welcome::draw_welcome;
use workspace_bar::draw_bar;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use crate::app::{App, Mode};
use crate::status;
use crate::theme::Theme;

pub fn draw(f: &mut Frame, app: &App) {
    let areas = layout(f.area(), app.sidebar_cols(), app.show_bar());
    if let Some(bar) = areas.bar {
        draw_bar(f, app, bar);
    }
    if let Some(sidebar) = areas.sidebar {
        draw_sidebar(f, app, sidebar);
    }
    if let Some(rail) = areas.rail {
        draw_rail(f, app, rail);
    }
    if app.workspace_empty() {
        draw_welcome(f, app, areas.main);
    }
    let mut focused = None;
    for (id, header, term) in tile_areas(app, areas.main) {
        if app.focused() == Some(id) {
            focused = Some(header.union(term));
        }
        draw_pane(f, app, id, header, term);
    }
    let theme = app.theme();
    for d in divider_areas(app, areas.main) {
        let col: Vec<Line> = d
            .rect
            .rows()
            .map(|row| {
                let (symbol, mark) = divider_cell(d.rect, row.y, focused);
                Line::from(symbol).fg(if mark { theme.accent } else { theme.border })
            })
            .collect();
        f.render_widget(
            Paragraph::new(col).style(Style::default().bg(theme.base)),
            d.rect,
        );
    }
    if fades_background(app, f.area()) {
        let above = Rect {
            height: areas.status.y.saturating_sub(f.area().y),
            ..f.area()
        };
        fade(f.buffer_mut(), above, &theme);
    }
    status::draw(f, app, areas.status);
    if app.mode == Mode::Prefix {
        draw_prefix_menu(f, app, areas.status);
    }
    if app.mode == Mode::Issues {
        draw_issues(f, app);
    }
    if let Some(form) = &app.spawn
        && !app.workspace_empty()
    {
        // On the welcome screen the list is built in.
        draw_spawn_dialog(f, app, form);
    }
    if let Mode::SplitPick { dir, selected } = app.mode {
        draw_split_menu(f, app, dir, selected);
    }
    if let Mode::Overview { selected } = app.mode {
        draw_overview(f, app, selected);
    }
    if let Mode::Board { selected } = app.mode {
        draw_board(f, app, selected);
    }
    if let Mode::Files { selected } = app.mode {
        draw_files(f, app, selected);
    }
    if let Mode::Away { selected } = app.mode {
        draw_away(f, app, selected);
    }
    if let Mode::Navigator { selected } = app.mode {
        draw_navigator(f, app, selected);
    }
    if let Mode::Menu { on, selected } = app.mode {
        draw_menu(f, app, on, selected);
    }
    if let Mode::ThemePick { selected } = app.mode {
        draw_theme_menu(f, app, selected);
    }
    if let Mode::Palette { selected } = app.mode {
        draw_palette(f, app, selected);
    }
    if let Mode::Confirm(pending) = app.mode {
        draw_confirm(f, app, pending);
    }
    if app.mode == Mode::PrPreview {
        draw_pr_preview(f, app);
    }
    if app.mode == Mode::CatchUp {
        draw_catch_up(f, app);
    }
    if let Mode::Help { scroll } = app.mode {
        draw_help(f, app, scroll);
    }
    if app.mode == Mode::PhoneView {
        draw_phone_view(f, app);
    }
    if let Mode::PhoneDevices { selected } = app.mode {
        draw_phone_devices(f, app, selected);
    }
    if let Some((what, title)) = rename_target(app)
        && !renames_in_place(app, f.area(), what)
    {
        let theme = app.theme();
        let keys = hints(&theme, &[("enter", "save"), ("esc", "cancel")]);
        draw_input_dialog(f, &theme, title, &app.input, keys);
    }
    draw_toasts(f, app, areas.main);
}

/// Whether a centered overlay is up. Menus that sit beside what they act on
/// don't count, and the theme preview needs true colors.
fn fades_background(app: &App, screen: Rect) -> bool {
    if let Some((what, _)) = rename_target(app) {
        return !renames_in_place(app, screen, what);
    }
    match app.mode {
        // On the welcome screen the agent list is the screen itself.
        Mode::Spawn => !app.workspace_empty(),
        Mode::Confirm(_)
        | Mode::SplitPick { .. }
        | Mode::Overview { .. }
        | Mode::Board { .. }
        | Mode::Files { .. }
        | Mode::Away { .. }
        | Mode::Navigator { .. }
        | Mode::PrPreview
        | Mode::CatchUp
        | Mode::PhoneView
        | Mode::PhoneDevices { .. }
        | Mode::Help { .. }
        | Mode::Palette { .. }
        | Mode::Issues => true,
        _ => false,
    }
}

/// Mutes the text in `area`. `DIM` is rendered inconsistently and the default
/// theme's `Reset` colors can't be blended, so the foreground is replaced.
fn fade(buf: &mut Buffer, area: Rect, theme: &Theme) {
    let area = area.intersection(buf.area);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            cell.fg = theme.muted;
            cell.modifier.remove(Modifier::BOLD);
        }
    }
}
