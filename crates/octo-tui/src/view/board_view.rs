//! The board view.

use octo_protocol::{PaneId, PaneInfo};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use super::labels::{display_name, pr_color, pr_label, sidebar_glyph, state_age};
use super::layout::layout;
use super::text::{printable, truncate, truncate_start, width};
use crate::app::App;
use crate::board;
use crate::board::Column;

/// The board's part of the screen: everything above the status line.
pub(super) fn board_area(app: &App, screen: Rect) -> Rect {
    let status = layout(screen, app.sidebar_cols(), app.show_bar()).status;
    Rect {
        height: status.y.saturating_sub(screen.y),
        ..screen
    }
}

/// The (column, row) of the selected card among `columns`.
fn board_position(
    app: &App,
    columns: &[Vec<PaneId>; 5],
    selected: Option<PaneId>,
) -> Option<(usize, usize)> {
    let selected = app.board_selected(selected)?;
    columns.iter().enumerate().find_map(|(c, cards)| {
        let row = cards.iter().position(|&id| id == selected)?;
        Some((c, row))
    })
}

/// The cards of the board and where each is drawn; `None` when the columns
/// don't fit.
pub(super) fn board_cards(
    app: &App,
    area: Rect,
    selected: Option<PaneId>,
) -> Option<Vec<(PaneId, Rect)>> {
    let columns = app.board_columns();
    let at = board_position(app, &columns, selected);
    let lens = std::array::from_fn(|c| columns[c].len());
    let cards = board::layout(area, lens, at)?;
    Some(
        cards
            .into_iter()
            .map(|(column, row, card)| (columns[column][row], card))
            .collect(),
    )
}

/// How many agents have no card, as `3 idle, 1 exited`.
fn board_footer(app: &App) -> String {
    let (idle, exited) = app.board_quiet();
    let parts: Vec<String> = [(idle, "idle"), (exited, "exited")]
        .into_iter()
        .filter(|&(n, _)| n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
    parts.join(", ")
}

/// A line of the board's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BoardRow {
    Head(Column),
    Card(PaneId),
}

/// The lines of the list the board is when its columns don't fit, and where
/// each goes: the last row of `area` is left to the footer, and the list
/// scrolls to show the selected card.
pub(super) fn board_list(app: &App, area: Rect, selected: Option<PaneId>) -> Vec<(BoardRow, Rect)> {
    let rows: Vec<BoardRow> = Column::ALL
        .into_iter()
        .zip(app.board_columns())
        .filter(|(_, cards)| !cards.is_empty())
        .flat_map(|(column, cards)| {
            std::iter::once(BoardRow::Head(column)).chain(cards.into_iter().map(BoardRow::Card))
        })
        .collect();
    let height = area.height.saturating_sub(1);
    let selected = app.board_selected(selected);
    let at = rows
        .iter()
        .position(|&r| Some(r) == selected.map(BoardRow::Card));
    let first = at.map_or(0, |at| (at + 1).saturating_sub(usize::from(height)));
    rows.into_iter()
        .skip(first)
        .zip(area.y..area.y + height)
        .map(|(row, y)| {
            let line = Rect {
                y,
                height: 1,
                ..area
            };
            (row, line)
        })
        .collect()
}

/// One agent on a line of the board's list.
fn board_line(app: &App, info: &PaneInfo, room: usize) -> Line<'static> {
    let theme = app.theme();
    let (glyph, color) = sidebar_glyph(app, info);
    let name = truncate(&printable(&display_name(info)), 20);
    let head = format!(" {name:<20} {:>4}  ", state_age(info));
    let mut spans = vec![
        Span::styled(format!("  {glyph}"), Style::default().fg(color)),
        Span::raw(head),
    ];
    let mut room = room.saturating_sub(spans.iter().map(Span::width).sum());
    if let Some(pr) = pr_label(info).filter(|pr| width(pr) < room) {
        room -= width(&pr) + 1;
        spans.push(Span::raw(pr).fg(pr_color(info, &theme)));
        spans.push(Span::raw(" "));
    }
    let text = match &info.activity {
        Some(a) => Some(&a.text),
        None => info.branch.as_ref(),
    };
    if let Some(text) = text {
        spans.push(Span::raw(truncate(&printable(text), room)).fg(theme.muted));
    }
    Line::from(spans)
}

/// Every agent with something to show, in the column its work stands at.
pub(super) fn draw_board(f: &mut Frame, app: &App, selected: Option<PaneId>) {
    let theme = app.theme();
    let area = board_area(app, f.area());
    f.render_widget(Clear, area);
    match board_cards(app, area, selected) {
        Some(cards) => draw_board_columns(f, app, area, selected, cards),
        None => draw_board_list(f, app, area, selected),
    }
    if app.board_selected(selected).is_none() {
        // Below the headings, when there are any.
        let row = Rect {
            y: area.y + 2,
            height: 1,
            ..area
        };
        let empty = Line::from("No agents on the board").fg(theme.muted);
        f.render_widget(empty.centered(), row.intersection(area));
    }
    let footer = Rect {
        y: area.bottom().saturating_sub(1),
        height: 1,
        ..area
    };
    let text = format!(" {}", board_footer(app));
    f.render_widget(Line::from(text).fg(theme.muted), footer.intersection(area));
}

fn draw_board_columns(
    f: &mut Frame,
    app: &App,
    area: Rect,
    selected: Option<PaneId>,
    cards: Vec<(PaneId, Rect)>,
) {
    let theme = app.theme();
    let columns = app.board_columns();
    let selected = app.board_selected(selected);
    for (c, column) in Column::ALL.into_iter().enumerate() {
        let place = board::column_area(area, c);
        let heading = format!(" {} {}", column.title(), columns[c].len());
        let heading = Line::from(heading).fg(theme.text).bold();
        f.render_widget(heading, Rect { height: 1, ..place });
        let shown = cards.iter().filter(|(id, _)| columns[c].contains(id));
        let (count, bottom) = shown.fold((0, place.y + 1), |(n, y), (_, card)| {
            (n + 1, y.max(card.bottom()))
        });
        let more = columns[c].len() - count;
        if more > 0 {
            let row = Rect {
                y: bottom,
                height: 1,
                ..place
            };
            f.render_widget(Line::from(format!(" +{more} more")).fg(theme.muted), row);
        }
    }
    for (id, card) in cards {
        if let Some(entry) = app.panes.iter().find(|p| p.info.id == id) {
            draw_board_card(f, app, &entry.info, selected == Some(id), card);
        }
    }
}

fn draw_board_list(f: &mut Frame, app: &App, area: Rect, selected: Option<PaneId>) {
    let theme = app.theme();
    let columns = app.board_columns();
    let selected = app.board_selected(selected);
    for (row, place) in board_list(app, area, selected) {
        match row {
            BoardRow::Head(column) => {
                let count = columns[column as usize].len();
                let heading = format!(" {} {count}", column.title());
                f.render_widget(Line::from(heading).fg(theme.text).bold(), place);
            }
            BoardRow::Card(id) => {
                let Some(entry) = app.panes.iter().find(|p| p.info.id == id) else {
                    continue;
                };
                let mut line = board_line(app, &entry.info, usize::from(place.width));
                if selected == Some(id) {
                    line = line.bg(theme.selection).bold();
                }
                f.render_widget(line, place);
            }
        }
    }
}

/// One card: name and age on the top border, what the agent does and where its
/// work is inside, and its workspace below when there are several.
fn draw_board_card(f: &mut Frame, app: &App, info: &PaneInfo, selected: bool, area: Rect) {
    let theme = app.theme();
    let (glyph, color) = sidebar_glyph(app, info);
    let (border, kind) = if selected {
        (theme.accent, BorderType::Thick)
    } else {
        (theme.border, BorderType::Plain)
    };
    let mut block = Block::bordered()
        .border_type(kind)
        .border_style(Style::default().fg(border));
    let room = usize::from(area.width.saturating_sub(2));
    let age = state_age(info);
    let age = if age.is_empty() {
        age
    } else {
        format!(" {age} ")
    };
    let name = printable(&display_name(info));
    let name = truncate(&name, room.saturating_sub(4 + width(&age)));
    let title = Line::from(vec![
        Span::styled(format!(" {glyph} "), Style::default().fg(color)),
        Span::raw(name).fg(theme.text).bold(),
        Span::raw(" "),
    ]);
    block = block
        .title_top(title)
        .title_top(Line::from(age).fg(theme.muted).right_aligned());
    if app.workspaces.len() > 1
        && let Some(w) = app.workspaces.iter().find(|w| w.id == info.workspace)
    {
        let name = truncate(&printable(&w.name), room.saturating_sub(2));
        block = block.title_bottom(Line::from(format!(" {name} ")).fg(theme.muted));
    }
    let inner = block.inner(area);
    f.render_widget(block, area);

    let room = usize::from(inner.width);
    let activity = info.activity.as_ref().map_or_else(Line::default, |a| {
        let color = if a.kind == octo_protocol::ActivityKind::Permission {
            theme.waiting
        } else {
            theme.muted
        };
        Line::from(truncate(&printable(&a.text), room)).fg(color)
    });
    let mut stats = Vec::new();
    if let Some(c) = info.changes.filter(|c| c.insertions > 0 || c.deletions > 0) {
        stats.push(Span::raw(format!(" +{}", c.insertions)).fg(theme.ok));
        stats.push(Span::raw(format!(" −{}", c.deletions)).fg(theme.error));
    }
    let left = room.saturating_sub(stats.iter().map(Span::width).sum());
    let place = match pr_label(info) {
        Some(pr) => Some(Span::raw(truncate(&pr, left)).fg(pr_color(info, &theme))),
        None => info
            .branch
            .as_ref()
            .map(|b| Span::raw(truncate_start(&printable(b), left)).fg(theme.muted)),
    };
    let mut work: Vec<Span> = place.into_iter().collect();
    work.extend(stats);
    f.render_widget(Paragraph::new(vec![activity, Line::from(work)]), inner);
}
