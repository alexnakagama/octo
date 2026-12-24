//! The help screen.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};

use super::dialogs::overlay_block;
use super::text::width;
use crate::app::{App, Prefix};
use crate::help;
use crate::theme::Theme;

/// Columns of blank space between the help screen's two columns.
const HELP_GAP: u16 = 3;
/// The narrowest inner width that fits two help columns.
const HELP_TWO_COLUMNS: u16 = 72;

/// Where the help screen goes: centered above the status line.
pub(super) fn help_area(screen: Rect) -> Rect {
    let above = screen.height.saturating_sub(1);
    let width = screen.width.min(96);
    // Tall enough for two columns, which is all a wide screen needs.
    let inner = width.saturating_sub(2);
    let rows = help_split(help::sections(&Prefix::default(), true), inner)
        .iter()
        .map(|column| help_height(column))
        .max()
        .unwrap_or(0);
    let height = u16::try_from(rows + 2).unwrap_or(u16::MAX).min(above);
    Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (above - height) / 2,
        width,
        height,
    )
}

/// The rows a column of sections takes: each has a title, and a blank line
/// separates it from the next.
fn help_height(column: &[help::Section]) -> usize {
    let rows: usize = column.iter().map(|s| s.rows.len() + 2).sum();
    rows.saturating_sub(1)
}

/// The sections of each column, in reading order and as even as they go.
fn help_split(mut sections: Vec<help::Section>, inner_width: u16) -> Vec<Vec<help::Section>> {
    if inner_width < HELP_TWO_COLUMNS {
        return vec![sections];
    }
    let at = (1..sections.len())
        .min_by_key(|&at| help_height(&sections[..at]).max(help_height(&sections[at..])))
        .unwrap_or(sections.len());
    let rest = sections.split_off(at);
    vec![sections, rest]
}

/// How far the help screen scrolls on `screen`, and the rows of a page.
pub fn help_bounds(app: &App, screen: Rect) -> (usize, usize) {
    let inner = Block::bordered().inner(help_area(screen));
    let rows = help_split(help::sections(&app.prefix, true), inner.width)
        .iter()
        .map(|column| help_height(column))
        .max()
        .unwrap_or(0);
    let visible = usize::from(inner.height);
    (rows.saturating_sub(visible), visible.max(1))
}

/// A key drawn as a chip.
fn keycap(key: &str, theme: &Theme) -> Span<'static> {
    Span::styled(
        format!(" {key} "),
        Style::default()
            .bg(theme.surface_focused)
            .fg(theme.text)
            .bold(),
    )
}

fn help_column(sections: &[help::Section], theme: &Theme) -> Vec<Line<'static>> {
    let key_width = sections
        .iter()
        .flat_map(|s| &s.rows)
        .map(|(key, _)| width(key))
        .max()
        .unwrap_or(0);
    let mut lines = Vec::new();
    for section in sections {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.push(Line::from(section.title).fg(theme.accent).bold());
        lines.extend(section.rows.iter().map(|(key, what)| {
            let pad = " ".repeat(key_width - width(key) + 1);
            Line::from(vec![
                keycap(key, theme),
                Span::raw(pad),
                Span::styled(*what, Style::default().fg(theme.muted)),
            ])
        }));
    }
    lines
}

/// The versions and the theme in use.
fn help_footer(app: &App) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let theme = &app.saved_theme_name;
    let mut footer = format!(" octo {version} · theme {theme}");
    if app.server_version != version {
        footer.push_str(&format!(" · server {}", app.server_version));
    }
    footer.push(' ');
    footer
}

pub(super) fn draw_help(f: &mut Frame, app: &App, scroll: usize) {
    let theme = app.theme();
    let area = help_area(f.area());
    let block = overlay_block(&theme)
        .title(" help ")
        .title_bottom(Line::from(help_footer(app)).fg(theme.muted));
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    let scroll = scroll.min(help_bounds(app, f.area()).0);
    let scroll = u16::try_from(scroll).unwrap_or(u16::MAX);
    let columns = help_split(help::sections(&app.prefix, true), inner.width);
    let areas = Layout::horizontal(vec![Constraint::Fill(1); columns.len()])
        .spacing(HELP_GAP)
        .split(inner.inner(Margin::new(1, 0)));
    for (sections, &column) in columns.iter().zip(areas.iter()) {
        let lines = help_column(sections, &theme);
        f.render_widget(Paragraph::new(lines).scroll((scroll, 0)), column);
    }
}
