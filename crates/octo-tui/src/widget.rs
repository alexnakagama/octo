//! Renders a `vt100` screen into a ratatui buffer (ADR 0002: our own small
//! adapter instead of `tui-term`, which pins an older `vt100`).

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Widget;

use crate::select::Selection;

pub struct TermView<'a> {
    screen: &'a vt100::Screen,
    selection: Option<&'a Selection>,
}

impl<'a> TermView<'a> {
    pub fn new(screen: &'a vt100::Screen) -> Self {
        TermView {
            screen,
            selection: None,
        }
    }

    /// Highlights the cells of `sel`; `screen` should be [`Selection::screen`].
    pub fn selection(self, sel: Option<&'a Selection>) -> Self {
        TermView {
            selection: sel,
            ..self
        }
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
        let rows = rows.get().min(area.height);
        let cols = cols.get().min(area.width);
        for row in 0..rows {
            for col in 0..cols {
                let Some(cell) = self.screen.cell(row, col) else {
                    continue;
                };
                // The leading half of a wide char covers this cell.
                if cell.is_wide_continuation() {
                    continue;
                }
                let Some(out) = buf.cell_mut((area.x + col, area.y + row)) else {
                    continue;
                };
                if cell.has_contents() {
                    out.set_symbol(cell.contents());
                }
                out.set_style(style(cell));
                // Toggled, so text that is already inverse still stands out.
                if self
                    .selection
                    .is_some_and(|s| s.contains(area.x + col, area.y + row))
                {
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
}
