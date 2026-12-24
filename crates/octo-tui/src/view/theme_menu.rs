//! The theme picker.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, List, ListItem, ListState};

use super::dialogs::{menu_highlight, overlay_block};
use super::text::{truncate, width};
use crate::app::App;
use crate::theme::Theme;

/// Splits the custom themes from the presets.
const CUSTOM_THEMES: &str = "custom";

/// A theme's swatches: a `●` per color, each between spaces.
const SWATCHES_WIDTH: u16 = 11;
/// Most columns of a theme's name in the picker.
const THEME_NAME_MAX: usize = 24;

/// The lines of the theme picker: a theme's index in [`App::themes`], or
/// `None` for the heading of the custom ones. Drawing, scrolling and
/// hit-testing all go through this.
pub(super) fn theme_rows(app: &App) -> Vec<Option<usize>> {
    let presets = Theme::presets().len();
    let mut rows: Vec<_> = (0..app.themes().count()).map(Some).collect();
    if rows.len() > presets {
        rows.insert(presets, None);
    }
    rows
}

/// The theme picker: bottom right, above the status line, so the sidebar and
/// pane headers stay visible during the preview.
pub(super) fn theme_area(app: &App, screen: Rect) -> Rect {
    // Borders, the mark of the saved theme and the spaces around it and the
    // longest name, and the swatches.
    let width = theme_name_width(app) as u16 + SWATCHES_WIDTH + 6;
    let height = u16::try_from(theme_rows(app).len() + 2).unwrap_or(u16::MAX);
    let above_status = Rect {
        height: screen.height.saturating_sub(1),
        ..screen
    };
    Rect::new(
        screen.right().saturating_sub(width).max(screen.x),
        above_status.bottom().saturating_sub(height).max(screen.y),
        width,
        height,
    )
    .intersection(above_status)
}

fn theme_name_width(app: &App) -> usize {
    app.themes()
        .map(|(name, _)| width(name))
        .max()
        .unwrap_or(0)
        .min(THEME_NAME_MAX)
}

/// The first line shown when only `height` fit.
pub(super) fn theme_offset(rows: &[Option<usize>], selected: usize, height: u16) -> usize {
    let at = rows.iter().position(|&row| row == Some(selected));
    at.map_or(0, |at| (at + 1).saturating_sub(usize::from(height)))
}

pub(super) fn draw_theme_menu(f: &mut Frame, app: &App, selected: usize) {
    let area = theme_area(app, f.area());
    let block = overlay_block(&app.theme()).title(" theme ");
    let inner = block.inner(area);
    let name_width = theme_name_width(app);
    let themes: Vec<_> = app.themes().collect();
    let rows = theme_rows(app);
    // The highlight covers only the name: a whole-row one would repaint the
    // swatches.
    let items: Vec<ListItem> = rows
        .iter()
        .map(|&row| {
            let Some((i, &(name, theme))) = row.and_then(|i| Some((i, themes.get(i)?))) else {
                let heading = Line::from(format!(" {CUSTOM_THEMES}"));
                return ListItem::new(heading.fg(app.theme().muted));
            };
            let mark = if name == app.saved_theme_name {
                '✓'
            } else {
                ' '
            };
            let name = truncate(name, name_width);
            let pad = " ".repeat(name_width.saturating_sub(width(&name)));
            let label = Span::raw(format!(" {mark} {name}{pad} "));
            let label = if i == selected {
                label.style(menu_highlight(&app.theme()))
            } else {
                label
            };
            let swatch = Style::default().bg(theme.base);
            let mut spans = vec![label, Span::styled(" ", swatch)];
            for color in [
                theme.accent,
                theme.working,
                theme.waiting,
                theme.ok,
                theme.error,
            ] {
                spans.push(Span::styled("●", swatch.fg(color)));
                spans.push(Span::styled(" ", swatch));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    let mut state = ListState::default()
        .with_offset(theme_offset(&rows, selected, inner.height))
        .with_selected(rows.iter().position(|&row| row == Some(selected)));
    f.render_widget(Clear, area);
    f.render_stateful_widget(List::new(items).block(block), area, &mut state);
}
