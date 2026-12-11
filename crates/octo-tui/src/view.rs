//! Layout and drawing. Reads [`App`]; never mutates it.

use octo_protocol::{AgentState, Size};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph};

use crate::app::{App, Mode};
use crate::widget::TermView;

const SIDEBAR_WIDTH: u16 = 30;
/// Below this total width the sidebar is hidden to leave room for the pane.
const MIN_WIDTH_FOR_SIDEBAR: u16 = SIDEBAR_WIDTH + 40;
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub struct Areas {
    pub sidebar: Option<Rect>,
    pub header: Rect,
    pub term: Rect,
    pub status: Rect,
}

impl Areas {
    pub fn term_size(&self) -> Size {
        Size::clamped(self.term.height, self.term.width)
    }
}

pub fn layout(area: Rect, show_sidebar: bool) -> Areas {
    let [main, status] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
    let (sidebar, pane) = if show_sidebar && main.width >= MIN_WIDTH_FOR_SIDEBAR {
        let [s, p] =
            Layout::horizontal([Constraint::Length(SIDEBAR_WIDTH), Constraint::Min(1)]).areas(main);
        (Some(s), p)
    } else {
        (None, main)
    };
    let [header, term] = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(pane);
    Areas {
        sidebar,
        header,
        term,
        status,
    }
}

fn state_glyph(state: AgentState, frame: usize) -> (&'static str, Color) {
    match state {
        AgentState::Starting => ("◌", Color::Blue),
        AgentState::Working => (SPINNER[frame % SPINNER.len()], Color::Yellow),
        AgentState::Waiting => ("●", Color::Magenta),
        AgentState::Idle => ("○", Color::DarkGray),
        AgentState::Exited { code: Some(0) } => ("✓", Color::Green),
        AgentState::Exited { .. } => ("✗", Color::Red),
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub fn draw(f: &mut Frame, app: &App) {
    let areas = layout(f.area(), app.show_sidebar);
    if let Some(sidebar) = areas.sidebar {
        draw_sidebar(f, app, sidebar);
    }
    draw_pane(f, app, &areas);
    draw_status(f, app, areas.status);
    if let Mode::Spawn { selected, worktree } = app.mode {
        draw_spawn_menu(f, app, selected, worktree);
    }
}

fn draw_sidebar(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::RIGHT)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(Line::from(" octo ").bold());
    let inner = block.inner(area);
    f.render_widget(block, area);

    let width = usize::from(inner.width);
    let items: Vec<ListItem> = app
        .panes
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let (glyph, color) = state_glyph(p.info.state, app.frame);
            let label = p.info.state.label();
            let name_width = width.saturating_sub(6 + label.len());
            let name = truncate(&p.info.name, name_width);
            let pad = name_width.saturating_sub(name.chars().count());
            let mut lines = vec![Line::from(vec![
                Span::raw(format!(" {} ", i + 1)).dark_gray(),
                Span::styled(format!("{glyph} "), Style::default().fg(color)),
                Span::raw(name),
                Span::raw(" ".repeat(pad + 1)),
                Span::styled(label, Style::default().fg(color)),
            ])];
            if let Some(title) = &p.info.title {
                lines.push(Line::from(
                    Span::raw(format!("     {}", truncate(title, width.saturating_sub(5))))
                        .dark_gray(),
                ));
            }
            ListItem::new(lines)
        })
        .collect();

    let mut state = ListState::default().with_selected(app.focused_index());
    let list = List::new(items).highlight_style(
        Style::default()
            .bg(Color::Indexed(236))
            .add_modifier(Modifier::BOLD),
    );
    f.render_stateful_widget(list, inner, &mut state);
}

fn draw_pane(f: &mut Frame, app: &App, areas: &Areas) {
    let Some(entry) = app.focused_entry() else {
        if matches!(app.mode, Mode::Spawn { .. }) {
            return; // The spawn menu says it all.
        }
        let msg = Paragraph::new(vec![
            Line::from("No agents running.").bold(),
            Line::from(""),
            Line::from("Press Ctrl-Space then c to start one."),
        ])
        .centered();
        let y = areas.term.y + areas.term.height / 2;
        let area = Rect::new(areas.term.x, y.saturating_sub(1), areas.term.width, 3)
            .intersection(areas.term);
        f.render_widget(msg, area);
        return;
    };

    let (glyph, color) = state_glyph(entry.info.state, app.frame);
    let mut spans = vec![
        Span::styled(format!(" {glyph} "), Style::default().fg(color)),
        Span::raw(entry.info.name.clone()).bold(),
        Span::raw(" · ").dark_gray(),
        Span::styled(entry.info.state.label(), Style::default().fg(color)),
    ];
    if let AgentState::Exited { code } = entry.info.state {
        let code = code.map_or("signal".to_owned(), |c| c.to_string());
        spans.push(Span::raw(format!(" ({code})")).dark_gray());
    }
    if let Some(place) = entry.info.branch.as_ref().or(entry.info.cwd.as_ref()) {
        spans.push(Span::raw(" · ").dark_gray());
        spans.push(Span::raw(place.clone()).dark_gray());
    }
    f.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(Color::Indexed(235))),
        areas.header,
    );

    let screen = entry.mirror.screen();
    f.render_widget(TermView::new(screen), areas.term);
    if app.mode == Mode::Normal && !screen.hide_cursor() && !entry.info.state.is_exited() {
        let (row, col) = screen.cursor_position();
        if row < areas.term.height && col < areas.term.width {
            f.set_cursor_position((areas.term.x + col, areas.term.y + row));
        }
    }
}

fn draw_status(f: &mut Frame, app: &App, area: Rect) {
    let key = |k: &'static str| Span::styled(k, Style::default().fg(Color::Cyan).bold());
    let mut spans: Vec<Span> = match app.mode {
        Mode::Prefix => vec![
            Span::styled(
                " PREFIX ",
                Style::default().bg(Color::Cyan).fg(Color::Black).bold(),
            ),
            Span::raw(" "),
            key("c"),
            Span::raw(" new  "),
            key("n/p"),
            Span::raw(" next/prev  "),
            key("1-9"),
            Span::raw(" focus  "),
            key("a"),
            Span::raw(" next waiting  "),
            key("x"),
            Span::raw(" close  "),
            key("s"),
            Span::raw(" sidebar  "),
            key("["),
            Span::raw(" scroll  "),
            key("d"),
            Span::raw(" detach"),
        ],
        Mode::Spawn { .. } => vec![
            Span::raw(" "),
            key("↑/↓"),
            Span::raw(" choose  "),
            key("enter"),
            Span::raw(" start  "),
            key("esc"),
            Span::raw(" cancel"),
        ],
        Mode::Scroll => {
            let (offset, len) = app.focused_entry().map_or((0, 0), |e| {
                (e.mirror.scroll_offset(), e.mirror.scrollback_len())
            });
            vec![
                Span::styled(
                    format!(" SCROLL +{offset}/{len} "),
                    Style::default().bg(Color::Yellow).fg(Color::Black).bold(),
                ),
                Span::raw(" "),
                key("↑↓"),
                Span::raw(" "),
                key("PgUp/PgDn"),
                Span::raw(" "),
                key("g/G"),
                Span::raw("  "),
                key("q"),
                Span::raw(" exit"),
            ]
        }
        Mode::Normal => vec![
            Span::raw(" "),
            key("Ctrl-Space"),
            Span::raw(" commands"),
            Span::raw(format!("  ·  {} agents", app.panes.len())).dark_gray(),
        ],
    };
    let waiting = app.waiting_count();
    if waiting > 0 {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            format!(" {waiting} waiting "),
            Style::default().bg(Color::Magenta).fg(Color::Black).bold(),
        ));
    }
    if let Some(msg) = app.flash() {
        spans.push(Span::raw("  "));
        spans.push(Span::raw(msg.to_owned()).yellow());
    }
    f.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(Color::Indexed(234))),
        area,
    );
}

fn draw_spawn_menu(f: &mut Frame, app: &App, selected: usize, worktree: bool) {
    let height = u16::try_from(app.profiles.len())
        .unwrap_or(u16::MAX)
        .saturating_add(2);
    let width = 32;
    let screen = f.area();
    let area = Rect::new(
        screen.x + screen.width.saturating_sub(width) / 2,
        screen.y + screen.height.saturating_sub(height) / 2,
        width,
        height,
    )
    .intersection(screen);

    let items: Vec<ListItem> = app
        .profiles
        .iter()
        .enumerate()
        .map(|(i, name)| {
            ListItem::new(Line::from(vec![
                Span::raw(format!(" {} ", i + 1)).dark_gray(),
                Span::raw(name.clone()),
            ]))
        })
        .collect();
    let list = List::new(items)
        .block(
            Block::bordered()
                .title(" start an agent ")
                .title_bottom(format!(
                    " [w] worktree: {} ",
                    if worktree { "on" } else { "off" }
                ))
                .border_style(Style::default().fg(Color::Cyan)),
        )
        .highlight_style(Style::default().bg(Color::Cyan).fg(Color::Black).bold());
    let mut state = ListState::default().with_selected(Some(selected));
    f.render_widget(Clear, area);
    f.render_stateful_widget(list, area, &mut state);
}

#[cfg(test)]
mod tests {
    use octo_client::Welcome;
    use octo_protocol::{PaneId, PaneInfo};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    #[test]
    fn layout_hides_sidebar_when_narrow() {
        let wide = layout(Rect::new(0, 0, 120, 40), true);
        assert!(wide.sidebar.is_some());
        assert_eq!(wide.term_size(), Size { rows: 38, cols: 90 });
        let narrow = layout(Rect::new(0, 0, 50, 20), true);
        assert!(narrow.sidebar.is_none());
        assert_eq!(narrow.term.width, 50);
    }

    #[test]
    fn draws_sidebar_and_status() {
        let app = App::new(
            Welcome {
                server_version: "t".into(),
                panes: vec![PaneInfo {
                    id: PaneId(1),
                    name: "claude".into(),
                    command: vec!["claude".into()],
                    cwd: None,
                    state: AgentState::Waiting,
                    title: None,
                    branch: None,
                }],
                profiles: vec!["claude".into()],
            },
            None,
        );
        let mut term = Terminal::new(TestBackend::new(100, 10)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let text: String = term
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("claude"));
        assert!(text.contains("waiting"));
        assert!(text.contains("1 waiting"));
    }
}
