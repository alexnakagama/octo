//! Renders a `vt100` screen into a ratatui buffer (ADR 0002: our own small
//! adapter instead of `tui-term`, which pins an older `vt100`).

use ratatui::buffer::Buffer;
use ratatui::crossterm::cursor::SetCursorStyle;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Widget;

use crate::search::Query;
use crate::select::Selection;

/// The search matches to highlight.
pub struct Matches<'a> {
    pub query: &'a Query,
    /// The current match as (row, column) of the screen.
    pub current: Option<(u16, u16)>,
    pub style: Style,
    pub current_style: Style,
}

pub struct TermView<'a> {
    screen: &'a vt100::Screen,
    selection: Option<&'a Selection>,
    rows: Option<&'a [u16]>,
    matches: Option<Matches<'a>>,
    dim: bool,
}

impl<'a> TermView<'a> {
    pub fn new(screen: &'a vt100::Screen) -> Self {
        TermView {
            screen,
            selection: None,
            rows: None,
            matches: None,
            dim: false,
        }
    }

    /// Highlights the cells of `sel`; `screen` should be [`Selection::screen`].
    pub fn selection(self, sel: Option<&'a Selection>) -> Self {
        TermView {
            selection: sel,
            ..self
        }
    }

    /// Highlights what matches in the rows drawn.
    pub fn matches(self, matches: Option<Matches<'a>>) -> Self {
        TermView { matches, ..self }
    }

    /// Adds `Modifier::DIM` to every cell drawn.
    pub fn dim(self, on: bool) -> Self {
        TermView { dim: on, ..self }
    }

    /// Draws these screen rows, top down, instead of the screen from its top.
    pub fn rows(self, rows: &'a [u16]) -> Self {
        TermView {
            rows: Some(rows),
            ..self
        }
    }
}

/// The command that gives the real terminal's cursor this shape.
pub fn set_cursor_style(style: vt100::CursorStyle) -> SetCursorStyle {
    use vt100::CursorStyle as S;
    match style {
        S::Default => SetCursorStyle::DefaultUserShape,
        S::BlinkBlock => SetCursorStyle::BlinkingBlock,
        S::SteadyBlock => SetCursorStyle::SteadyBlock,
        S::BlinkUnderline => SetCursorStyle::BlinkingUnderScore,
        S::SteadyUnderline => SetCursorStyle::SteadyUnderScore,
        S::BlinkVerticalBar => SetCursorStyle::BlinkingBar,
        S::SteadyVerticalBar => SetCursorStyle::SteadyBar,
    }
}

fn color(c: vt100::Color) -> Color {
    match c {
        vt100::Color::Default => Color::Reset,
        vt100::Color::Idx(i) => Color::Indexed(i),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

fn style(cell: &vt100::Cell) -> Style {
    let mut m = Modifier::empty();
    if cell.bold() {
        m |= Modifier::BOLD;
    }
    if cell.dim() {
        m |= Modifier::DIM;
    }
    if cell.italic() {
        m |= Modifier::ITALIC;
    }
    if cell.underline() {
        m |= Modifier::UNDERLINED;
    }
    if cell.inverse() {
        m |= Modifier::REVERSED;
    }
    Style::default()
        .fg(color(cell.fgcolor()))
        .bg(color(cell.bgcolor()))
        .add_modifier(m)
}

impl Widget for TermView<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let (rows, cols) = self.screen.size();
        let cols = cols.get().min(area.width);
        // Screen rows to draw, one per line of `area`.
        let lines = (0..area.height).map_while(|line| match self.rows {
            Some(chosen) => chosen.get(usize::from(line)).map(|&row| (line, row)),
            None => (line < rows.get()).then_some((line, line)),
        });
        for (line, row) in lines {
            let found = match &self.matches {
                Some(m) => m.query.row_matches(self.screen, row),
                None => Vec::new(),
            };
            for col in 0..cols {
                let Some(cell) = self.screen.cell(row, col) else {
                    continue;
                };
                // The leading half of a wide char covers this cell.
                if cell.is_wide_continuation() {
                    continue;
                }
                let (x, y) = (area.x + col, area.y + line);
                let Some(out) = buf.cell_mut((x, y)) else {
                    continue;
                };
                // A wide char cut by the right edge would cover what is next to it.
                if cell.has_contents() && !(cell.is_wide() && col + 1 == area.width) {
                    out.set_symbol(cell.contents());
                }
                out.set_style(style(cell));
                if self.dim {
                    out.modifier.insert(Modifier::DIM);
                }
                if let Some(m) = &self.matches
                    && let Some(span) = found.iter().find(|span| span.contains(&col))
                {
                    out.set_style(if m.current == Some((row, span.start)) {
                        m.current_style
                    } else {
                        m.style
                    });
                }
                // Toggled, so text that is already inverse still stands out.
                if self.selection.is_some_and(|s| s.contains(x, y)) {
                    out.modifier.toggle(Modifier::REVERSED);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use octo_protocol::PaneId;

    use super::*;

    #[test]
    fn renders_text_and_colors() {
        let rows = NonZeroU16::new(2).unwrap();
        let cols = NonZeroU16::new(6).unwrap();
        let mut p = vt100::Parser::new(rows, cols, 0);
        p.process(b"\x1b[1;32mok\x1b[0m!");
        let area = Rect::new(0, 0, 6, 2);
        let mut buf = Buffer::empty(area);
        TermView::new(p.screen()).render(area, &mut buf);

        let first = &buf[(0, 0)];
        assert_eq!(first.symbol(), "o");
        assert_eq!(first.fg, Color::Indexed(2));
        assert!(first.modifier.contains(Modifier::BOLD));
        assert_eq!(buf[(2, 0)].symbol(), "!");
        assert_eq!(buf[(2, 0)].fg, Color::Reset);
    }

    #[test]
    fn draws_chosen_rows_top_down() {
        let rows = NonZeroU16::new(3).unwrap();
        let cols = NonZeroU16::new(3).unwrap();
        let mut p = vt100::Parser::new(rows, cols, 0);
        p.process(b"a\r\nb\r\nc");
        let area = Rect::new(0, 0, 3, 3);
        let mut buf = Buffer::empty(area);
        TermView::new(p.screen())
            .rows(&[0, 2])
            .render(area, &mut buf);
        assert_eq!(buf[(0, 0)].symbol(), "a");
        assert_eq!(buf[(0, 1)].symbol(), "c");
        assert_eq!(buf[(0, 2)].symbol(), " ");
    }

    #[test]
    fn wide_char_cut_by_the_edge_is_blank() {
        let rows = NonZeroU16::new(1).unwrap();
        let cols = NonZeroU16::new(6).unwrap();
        let mut p = vt100::Parser::new(rows, cols, 0);
        p.process("ab\x1b[41m界".as_bytes());
        let mut buf = Buffer::empty(Rect::new(0, 0, 6, 1));
        TermView::new(p.screen()).render(Rect::new(0, 0, 3, 1), &mut buf);
        assert_eq!(buf[(2, 0)].symbol(), " ");
        assert_eq!(buf[(2, 0)].bg, Color::Indexed(1));
    }

    #[test]
    fn selected_cells_toggle_reversed() {
        let rows = NonZeroU16::new(1).unwrap();
        let cols = NonZeroU16::new(6).unwrap();
        let mut p = vt100::Parser::new(rows, cols, 0);
        p.process(b"a\x1b[7mb\x1b[0mc");
        let area = Rect::new(2, 3, 6, 1);
        let mut sel = Selection::new(PaneId(1), p.screen().clone(), (2, 3), 2, 3);
        sel.drag_to(3, 3);
        let mut buf = Buffer::empty(area);
        TermView::new(sel.screen())
            .selection(Some(&sel))
            .render(area, &mut buf);

        assert!(buf[(2, 3)].modifier.contains(Modifier::REVERSED));
        assert!(!buf[(3, 3)].modifier.contains(Modifier::REVERSED));
        assert!(!buf[(4, 3)].modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn dim_marks_every_cell_and_keeps_selection() {
        let rows = NonZeroU16::new(1).unwrap();
        let cols = NonZeroU16::new(4).unwrap();
        let mut p = vt100::Parser::new(rows, cols, 0);
        p.process(b"ab");
        let area = Rect::new(0, 0, 4, 1);
        let mut sel = Selection::new(PaneId(1), p.screen().clone(), (0, 0), 0, 0);
        sel.drag_to(1, 0);
        let mut buf = Buffer::empty(area);
        TermView::new(sel.screen())
            .selection(Some(&sel))
            .dim(true)
            .render(area, &mut buf);
        assert!(buf[(0, 0)].modifier.contains(Modifier::DIM));
        assert!(buf[(0, 0)].modifier.contains(Modifier::REVERSED));
        assert!(buf[(3, 0)].modifier.contains(Modifier::DIM));

        let mut plain = Buffer::empty(area);
        TermView::new(p.screen()).render(area, &mut plain);
        assert!(!plain[(0, 0)].modifier.contains(Modifier::DIM));
    }

    #[test]
    fn renders_scrollback_rows_when_scrolled() {
        let rows = NonZeroU16::new(2).unwrap();
        let cols = NonZeroU16::new(6).unwrap();
        let mut p = vt100::Parser::new(rows, cols, 10);
        p.process(b"a\r\nb\r\nc\r\nd");
        p.screen_mut().set_scrollback(2);
        let area = Rect::new(0, 0, 6, 2);
        let mut buf = Buffer::empty(area);
        TermView::new(p.screen()).render(area, &mut buf);

        assert_eq!(buf[(0, 0)].symbol(), "a");
        assert_eq!(buf[(0, 1)].symbol(), "b");
    }

    #[test]
    fn matches_are_styled_and_selection_toggles_on_top() {
        let rows = NonZeroU16::new(2).unwrap();
        let cols = NonZeroU16::new(6).unwrap();
        let mut p = vt100::Parser::new(rows, cols, 0);
        p.process(b"ab ab\r\nab");
        let query = Query::new("ab").unwrap();
        let area = Rect::new(0, 0, 6, 2);
        let mut sel = Selection::new(PaneId(1), p.screen().clone(), (0, 0), 0, 0);
        sel.drag_to(1, 0);
        let mut buf = Buffer::empty(area);
        TermView::new(sel.screen())
            .selection(Some(&sel))
            .matches(Some(Matches {
                query: &query,
                current: Some((0, 3)),
                style: Style::new().bg(Color::Blue),
                current_style: Style::new().bg(Color::Red),
            }))
            .render(area, &mut buf);

        assert_eq!(buf[(0, 0)].bg, Color::Blue);
        assert!(buf[(0, 0)].modifier.contains(Modifier::REVERSED));
        assert_eq!(buf[(2, 0)].bg, Color::Reset);
        assert_eq!(buf[(3, 0)].bg, Color::Red);
        assert_eq!(buf[(4, 0)].bg, Color::Red);
        assert_eq!(buf[(1, 1)].bg, Color::Blue);
    }
}
