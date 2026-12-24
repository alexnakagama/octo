//! The command palette and the issue picker.

use octo_protocol::PaneId;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, ListState, Paragraph};

use super::dialogs::overlay_block;
use super::labels::{display_name, state_glyph};
use super::navigator::navigator_workspace;
use super::text::{truncate, truncate_start, width};
use crate::app::App;
use crate::commands::Command;
use crate::palette::{PaletteLine, PaletteRow};
use crate::theme::Theme;

/// Where the palette goes: centered above the status line. Its size depends
/// only on the screen's, so it doesn't jump while typing.
pub(super) fn palette_area(screen: Rect) -> Rect {
    let above = screen.height.saturating_sub(1);
    let width = screen.width.min(64);
    let height = above.min(20);
    Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (above - height) / 2,
        width,
        height,
    )
}

/// The palette's input line and the list below it, inside its border.
pub(super) fn palette_parts(area: Rect) -> (Rect, Rect) {
    let inner = Block::bordered().inner(area);
    let [input, list] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    (input, list)
}

/// The line of `selected` and the first line shown when only `height` fit.
/// Scrolling only as far as the selection needs keeps the heading above a
/// group's first row in view. Used for both drawing and hit-testing.
pub(super) fn palette_scroll(
    lines: &[PaletteLine],
    selected: Option<PaletteRow>,
    height: u16,
) -> (Option<usize>, usize) {
    let at = selected.and_then(|row| lines.iter().position(|&l| l == PaletteLine::Row(row)));
    let offset = at.map_or(0, |at| (at + 1).saturating_sub(usize::from(height)));
    (at, offset)
}

/// The issue picker, where the palette would be.
pub(super) fn draw_issues(f: &mut Frame, app: &App) {
    let Some(picker) = &app.issues else {
        return;
    };
    let theme = app.theme();
    let area = palette_area(f.area());
    let block = overlay_block(&theme)
        .title(" issues ")
        .title_bottom(" space choose · enter start · esc close ");
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    picker.draw(f, inner, &theme);
}

pub(super) fn draw_palette(f: &mut Frame, app: &App, selected: Option<PaletteRow>) {
    let theme = app.theme();
    let area = palette_area(f.area());
    let (input, list) = palette_parts(area);
    f.render_widget(Clear, area);
    f.render_widget(overlay_block(&theme).title(" palette "), area);
    let room = usize::from(input.width).saturating_sub(2);
    let typed = format!(" {}▏", truncate_start(&app.input, room));
    f.render_widget(Paragraph::new(typed), input);

    let lines = app.palette_lines();
    if lines.is_empty() {
        f.render_widget(Paragraph::new(" no matches").fg(theme.muted), list);
        return;
    }
    let width = usize::from(list.width);
    let items: Vec<ListItem> = lines
        .iter()
        .map(|&line| {
            ListItem::new(match line {
                PaletteLine::Heading(title) => {
                    Line::from(format!(" {title}")).fg(theme.muted).bold()
                }
                PaletteLine::Row(PaletteRow::Pane(id)) => palette_pane(app, id, width),
                PaletteLine::Row(PaletteRow::Workspace(id)) => {
                    let mut line = navigator_workspace(app, id);
                    line.spans.insert(0, Span::raw("  "));
                    line
                }
                PaletteLine::Row(PaletteRow::Command(c)) => palette_command(c, &theme, width),
            })
        })
        .collect();
    let (at, offset) = palette_scroll(&lines, selected, list.height);
    let mut state = ListState::default().with_offset(offset).with_selected(at);
    let widget = List::new(items).highlight_style(Style::default().bg(theme.selection).bold());
    f.render_stateful_widget(widget, list, &mut state);
}

fn palette_pane(app: &App, id: PaneId, width: usize) -> Line<'static> {
    let Some(p) = app.panes.iter().find(|p| p.info.id == id) else {
        return Line::default();
    };
    let theme = app.theme();
    let (glyph, color) = state_glyph(p.info.state, app.frame, &theme);
    let name = truncate(&display_name(&p.info), 20);
    let pad = " ".repeat(20usize.saturating_sub(self::width(&name)));
    let state = format!(" {:<9} ", p.info.state.label());
    let used = 4 + 20 + self::width(&state);
    let workspace = app
        .workspaces
        .iter()
        .find(|w| w.id == p.info.workspace)
        .map_or("", |w| w.name.as_str());
    Line::from(vec![
        Span::styled(format!("  {glyph} "), Style::default().fg(color)),
        Span::raw(format!("{name}{pad}")),
        Span::styled(state, Style::default().fg(color)),
        Span::raw(truncate(workspace, width.saturating_sub(used))).fg(theme.muted),
    ])
}

/// A command's title, with its prefix key at the right edge.
fn palette_command(command: Command, theme: &Theme, width: usize) -> Line<'static> {
    let title = truncate(command.title(), width.saturating_sub(5));
    let key = command.key().map(String::from).unwrap_or_default();
    let gap = width.saturating_sub(4 + self::width(&title));
    Line::from(vec![
        Span::raw(format!("  {title}{}", " ".repeat(gap))),
        Span::styled(key, Style::default().fg(theme.accent).bold()),
    ])
}
