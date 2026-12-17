//! Draws the patch of the diff view: a bar per file, line numbers and the code.

use std::ops::Range;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use crate::app::DiffView;
use crate::highlight::Token;
use crate::review::{Comment, DiffFile, FileChange, Row, RowKind};
use crate::theme::{ROW_TINT, Theme, WORD_TINT};
use crate::view::{printable, truncate, truncate_start, width};

/// The patch behind a one-column gutter that marks commented lines.
pub fn draw(f: &mut Frame, diff: &DiffView, drafts: &[Comment], theme: &Theme, area: Rect) {
    if diff.split {
        return draw_split(f, diff, drafts, theme, area);
    }
    draw_rows(f, diff, drafts, theme, area, |at, _| {
        unified(diff, at, theme)
    });
}

/// The same, with the code before the change on the left and after it on the
/// right.
fn draw_split(f: &mut Frame, diff: &DiffView, drafts: &[Comment], theme: &Theme, area: Rect) {
    draw_rows(f, diff, drafts, theme, area, |at, room| {
        let kind = diff.parsed.rows.get(at).map(|r| r.kind);
        let (old, new) = match kind {
            Some(RowKind::Context) => (Some(at), Some(at)),
            Some(RowKind::Removed) => (Some(at), diff.parsed.partner.get(&at).copied()),
            Some(RowKind::Added) => (None, Some(at)),
            _ => return unified(diff, at, theme),
        };
        // One column goes to the divider.
        let left = room.saturating_sub(1) / 2;
        let right = room.saturating_sub(left + 1);
        let mut spans = side(diff, old, |r| r.old, theme, left);
        if room > 0 {
            spans.push(Span::styled("│", Style::default().fg(theme.border)));
        }
        spans.extend(side(diff, new, |r| r.new, theme, right));
        (spans, theme.base)
    });
}

/// A row across the full width, and its background.
fn unified(diff: &DiffView, at: usize, theme: &Theme) -> (Vec<Span<'static>>, Color) {
    let info = diff.parsed.rows.get(at);
    let line = diff.lines.get(at).map_or("", String::as_str);
    let number = info.and_then(|r| r.new.or(r.old));
    let tint =
        changed_color(info.map(|r| r.kind), theme).and_then(|color| theme.tint(color, ROW_TINT));
    (
        row(diff, at, number, line, theme),
        tint.unwrap_or(theme.base),
    )
}

/// One half of a split row, exactly `room` columns. Blank without a row.
fn side(
    diff: &DiffView,
    at: Option<usize>,
    number: fn(&Row) -> Option<u32>,
    theme: &Theme,
    room: usize,
) -> Vec<Span<'static>> {
    let Some(at) = at else {
        return vec![Span::raw(" ".repeat(room))];
    };
    let info = diff.parsed.rows.get(at);
    let line = diff.lines.get(at).map_or("", String::as_str);
    let mut spans = fit(row(diff, at, info.and_then(number), line, theme), room);
    let tint =
        changed_color(info.map(|r| r.kind), theme).and_then(|color| theme.tint(color, ROW_TINT));
    if let Some(tint) = tint {
        // A changed word keeps its own, stronger tint.
        for span in &mut spans {
            span.style.bg = span.style.bg.or(Some(tint));
        }
    }
    spans
}

/// `spans` cut or padded to exactly `room` columns.
fn fit(spans: Vec<Span<'static>>, room: usize) -> Vec<Span<'static>> {
    let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
    let cut = truncate(&text, room);
    let mut out = Vec::new();
    if cut == text {
        out = spans;
    } else {
        let mut kept = cut.strip_suffix('…').unwrap_or(&cut).len();
        for span in spans {
            let take = kept.min(span.content.len());
            kept -= take;
            let mut part = span.content[..take].to_owned();
            if kept == 0 {
                part.push_str(if cut.is_empty() { "" } else { "…" });
                out.push(Span::styled(part, span.style));
                break;
            }
            out.push(Span::styled(part, span.style));
        }
    }
    let pad = room.saturating_sub(width(&cut));
    if pad > 0 {
        out.push(Span::raw(" ".repeat(pad)));
    }
    out
}

/// Draws the rows on show. `content` gives what follows the gutter of a row
/// that isn't a file's header, from the row and the columns there are for it.
fn draw_rows(
    f: &mut Frame,
    diff: &DiffView,
    drafts: &[Comment],
    theme: &Theme,
    area: Rect,
    content: impl Fn(usize, usize) -> (Vec<Span<'static>>, Color),
) {
    let base = Style::default().fg(theme.text).bg(theme.base);
    if diff.lines.is_empty() {
        f.render_widget(
            Paragraph::new("no changes").style(base.fg(theme.muted)),
            area,
        );
        return;
    }
    let shown: Vec<usize> = diff
        .visible
        .iter()
        .copied()
        .skip(diff.offset)
        .take(usize::from(area.height))
        .collect();
    // What follows the gutter.
    let room = usize::from(area.width).saturating_sub(1);
    let across = |y| Rect::new(area.x, y, area.width, 1);
    f.render_widget(Block::new().style(base), area);
    for (y, &at) in (area.y..).zip(&shown) {
        let file = diff.parsed.rows.get(at).and_then(|r| r.file);
        let header = file
            .and_then(|f| diff.parsed.files.get(f))
            .filter(|f| f.first_row == at);
        // The only row left of a viewed file is its header.
        let folded = file.is_some_and(|f| diff.viewed.get(f) == Some(&true));
        let mut spans = vec![gutter(diff, drafts, theme, at, folded)];
        let bg = if let Some(header) = header {
            spans.extend(bar(header, folded, theme, room));
            theme.surface
        } else {
            let (row, bg) = content(at, room);
            spans.extend(row);
            bg
        };
        // A row at a time, so that its background reaches the right edge.
        let line = Paragraph::new(Line::from(spans)).style(base.bg(bg));
        f.render_widget(line, across(y));
    }
    // The cursor, or the whole range, across the full width.
    let (first, last) = diff.selected_rows();
    for (y, at) in (area.y..).zip(&shown) {
        if (first..=last).contains(at) {
            f.buffer_mut()
                .set_style(across(y), Style::default().bg(theme.selection));
        }
    }
}

/// The dot of a commented row. A folded header stands for every comment in its
/// file.
fn gutter(
    diff: &DiffView,
    drafts: &[Comment],
    theme: &Theme,
    at: usize,
    folded: bool,
) -> Span<'static> {
    let file = |row: usize| diff.parsed.rows.get(row).and_then(|r| r.file);
    let marked = |c: &&Comment| {
        if folded {
            file(c.rows.0) == file(at)
        } else {
            let covers = |row: &usize| (c.rows.0..=c.rows.1).contains(row);
            // Side by side, a row also shows its partner.
            let partner = diff.parsed.partner.get(&at).filter(|_| diff.split);
            covers(&at) || partner.is_some_and(covers)
        }
    };
    let mut marks = drafts.iter().filter(marked).peekable();
    if marks.peek().is_none() {
        Span::raw(" ")
    } else if marks.any(|c| c.outdated) {
        Span::styled("●", Style::default().fg(theme.warn))
    } else {
        Span::styled("●", Style::default().fg(theme.accent))
    }
}

/// A file's header: its path, what happened to it and the line counts, which
/// are kept whole when the path doesn't fit.
fn bar(file: &DiffFile, folded: bool, theme: &Theme, room: usize) -> Vec<Span<'static>> {
    let muted = Style::default().fg(theme.muted);
    let (head, name) = if folded {
        ("▸ ✓ ", muted)
    } else {
        ("▾ ", Style::default())
    };
    let added = format!("+{}", file.added);
    let removed = format!("−{}", file.removed);
    let taken = width(head) + 2 + width(&added) + 1 + width(&removed);
    let left = room.saturating_sub(taken);
    let note = match &file.change {
        FileChange::Modified => String::new(),
        FileChange::Added => "  new".to_owned(),
        FileChange::Deleted => "  deleted".to_owned(),
        FileChange::Renamed { from } => {
            const FROM: &str = "  from ";
            // The old path gets at most half, or what the new one leaves.
            let spare = left.saturating_sub(width(&printable(&file.path)));
            let budget = spare.max(left / 2).saturating_sub(width(FROM));
            format!("{FROM}{}", truncate_start(&printable(from), budget))
        }
    };
    let path = truncate_start(&printable(&file.path), left.saturating_sub(width(&note)));
    vec![
        Span::styled(head, name),
        Span::styled(path, name),
        Span::styled(note, muted),
        Span::raw("  "),
        Span::styled(added, Style::default().fg(theme.ok)),
        Span::raw(" "),
        Span::styled(removed, Style::default().fg(theme.error)),
    ]
}

/// The color of an added or removed row.
fn changed_color(kind: Option<RowKind>, theme: &Theme) -> Option<Color> {
    match kind {
        Some(RowKind::Added) => Some(theme.ok),
        Some(RowKind::Removed) => Some(theme.error),
        _ => None,
    }
}

/// Any other row: the number column, then the sign and the code.
fn row(
    diff: &DiffView,
    at: usize,
    number: Option<u32>,
    line: &str,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let kind = diff.parsed.rows.get(at).map(|r| r.kind);
    let number = number.map(|n| n.to_string()).unwrap_or_default();
    let number = format!("{number:>width$} ", width = diff.parsed.number_width);
    if kind == Some(RowKind::Hunk) {
        // The numbers say what `@@ -a,b +c,d @@` did; keep what follows it.
        let section = line
            .strip_prefix("@@ ")
            .and_then(|rest| rest.split_once("@@"))
            .map_or("", |(_, section)| section.trim());
        let text = format!("{number}⋯ {}", printable(section));
        return vec![Span::styled(text, Style::default().fg(theme.muted))];
    }
    // The sign is one byte.
    let (sign, rest) = line.split_at_checked(1).unwrap_or((line, ""));
    let Some(color) = changed_color(kind, theme) else {
        let tokens = tokens(diff, at, rest);
        if tokens.is_empty() || theme.syntax.is_none() {
            return vec![Span::raw(number), Span::raw(printable(line))];
        }
        let mut spans = vec![Span::raw(number), Span::raw(printable(sign))];
        spans.extend(code_spans(
            rest,
            tokens,
            None,
            theme,
            Style::default(),
            None,
        ));
        return spans;
    };
    let mark = Style::default().fg(color);
    let word_bg = theme.tint(color, WORD_TINT);
    // On a tint the code reads as any other; without one, color marks the row.
    let code = if word_bg.is_some() {
        Style::default()
    } else {
        mark
    };
    let mut spans = vec![
        Span::styled(number, mark),
        Span::styled(printable(sign), mark),
    ];
    let word = diff.parsed.words.get(&at).and_then(|words| {
        let range = words.start.checked_sub(1)?..words.end.checked_sub(1)?;
        rest.get(range.clone())?;
        Some(range)
    });
    let tokens = tokens(diff, at, rest);
    spans.extend(code_spans(rest, tokens, word, theme, code, word_bg));
    spans
}

/// The tokens of a row that can be sliced out of its code.
fn tokens<'a>(diff: &'a DiffView, at: usize, code: &str) -> Vec<&'a (Range<usize>, Token)> {
    let tokens = diff.tokens.get(at).map_or(&[][..], Vec::as_slice);
    tokens
        .iter()
        .filter(|(range, _)| code.get(range.clone()).is_some())
        .collect()
}

/// The code of a row, split where a token or the changed word starts or ends.
fn code_spans(
    code: &str,
    tokens: Vec<&(Range<usize>, Token)>,
    word: Option<Range<usize>>,
    theme: &Theme,
    style: Style,
    word_bg: Option<Color>,
) -> Vec<Span<'static>> {
    let mut edges = vec![0, code.len()];
    for range in tokens.iter().map(|(range, _)| range).chain(&word) {
        edges.extend([range.start, range.end]);
    }
    edges.sort_unstable();
    edges.dedup();
    let mut spans: Vec<Span<'static>> = Vec::new();
    for edge in edges.windows(2) {
        let (start, end) = (edge[0], edge[1]);
        let Some(text) = code.get(start..end) else {
            continue;
        };
        let mut part = style;
        let token = tokens.iter().find(|(range, _)| range.contains(&start));
        if let Some(fg) = token.and_then(|(_, token)| theme.syntax(*token)) {
            part = part.fg(fg);
        }
        if word.as_ref().is_some_and(|w| w.contains(&start)) {
            part = part.add_modifier(Modifier::BOLD);
            if let Some(bg) = word_bg {
                part = part.bg(bg);
            }
        }
        // Without syntax colors the split points vanish again.
        match spans.last_mut() {
            Some(last) if last.style == part => last.content.to_mut().push_str(&printable(text)),
            _ => spans.push(Span::styled(printable(text), part)),
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use octo_protocol::PaneId;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::review;

    fn view(patch: &str) -> DiffView {
        let lines: Vec<String> = patch.lines().map(str::to_owned).collect();
        let parsed = review::parse(&lines);
        DiffView {
            pane: PaneId(1),
            offset: 0,
            truncated: false,
            cursor: 0,
            anchor: None,
            split: false,
            viewed: vec![false; parsed.files.len()],
            visible: (0..lines.len()).filter(|&i| !parsed.hidden[i]).collect(),
            tokens: Default::default(),
            parsed,
            lines,
        }
    }

    /// The rows drawn, without trailing blanks.
    fn drawn(diff: &DiffView, columns: u16) -> Vec<String> {
        let height = diff.visible.len() as u16;
        let mut term = Terminal::new(TestBackend::new(columns, height)).unwrap();
        let theme = Theme::default();
        term.draw(|f| draw(f, diff, &[], &theme, f.area())).unwrap();
        let buffer = term.backend().buffer();
        (0..height)
            .map(|y| {
                let row: String = (0..columns).map(|x| buffer[(x, y)].symbol()).collect();
                row.trim_end().to_owned()
            })
            .collect()
    }

    #[test]
    fn numbers_each_row_and_shortens_hunk_headers() {
        let diff = view(
            "diff --git a/a b/a\nindex 1..2 100644\n--- a/a\n+++ b/a\n\
             @@ -9,2 +99,2 @@ fn main() {\n \tsame\n-old\x1b\n+new\n\
             \\ No newline at end of file\n@@ -200 +300 @@\n-x\n+y\n\
             untracked: notes",
        );
        assert_eq!(
            drawn(&diff, 40),
            [
                " ▾ a  +2 −2",
                "     ⋯ fn main() {",
                "  99      same",
                "  10 -old",
                " 100 +new",
                "     \\ No newline at end of file",
                "     ⋯",
                " 200 -x",
                " 300 +y",
                "     untracked: notes",
            ]
        );
    }

    #[test]
    fn file_bars_say_what_happened() {
        let diff = view(
            "diff --git a/n b/n\nnew file mode 100644\n@@ -0,0 +1 @@\n+a\n\
             diff --git a/d b/d\ndeleted file mode 100644\n@@ -1 +0,0 @@\n-a\n\
             diff --git a/from b/to\nsimilarity index 100%\nrename from from\nrename to to",
        );
        let rows = drawn(&diff, 40);
        let bars: Vec<&str> = rows.iter().filter_map(|r| r.strip_prefix(" ▾ ")).collect();
        assert_eq!(
            bars,
            ["n  new  +1 −0", "d  deleted  +0 −1", "to  from from  +0 −0"]
        );
    }

    #[test]
    fn tints_changed_rows_and_words() {
        // A tab and wide characters come before the changed word.
        let diff = view("@@ -1 +1 @@\n-\t修 = old;\n+\t修 = new;");
        for theme in [Theme::parse("octo").unwrap(), Theme::default()] {
            let mut term = Terminal::new(TestBackend::new(30, 3)).unwrap();
            let mut draw_with = |diff: &DiffView| {
                term.draw(|f| draw(f, diff, &[], &theme, f.area())).unwrap();
                term.backend().buffer().clone()
            };
            let buffer = draw_with(&diff);
            for (y, color) in [(1, theme.error), (2, theme.ok)] {
                let row = theme.tint(color, ROW_TINT).unwrap_or(theme.base);
                let word = theme.tint(color, WORD_TINT).unwrap_or(theme.base);
                let code = if theme.tint(color, ROW_TINT).is_some() {
                    theme.text
                } else {
                    color
                };
                let at = |x: u16| {
                    let cell = &buffer[(x, y)];
                    let bold = cell.modifier.contains(Modifier::BOLD);
                    (cell.symbol(), cell.fg, cell.bg, bold)
                };
                // Gutter, number and sign, then the tab and the wide character.
                assert_eq!(at(3), ("1", color, row, false));
                assert_eq!(at(5).1, color);
                assert_eq!(at(10), ("修", code, row, false));
                assert_eq!(at(29), (" ", theme.text, row, false));
                // Only the changed word is marked, where it lands on screen.
                let marked: Vec<u16> = (0..30).filter(|&x| at(x).3).collect();
                assert_eq!(marked, [15, 16, 17]);
                assert_eq!(at(15), (if y == 1 { "o" } else { "n" }, code, word, true));
            }

            let mut selected = diff.clone();
            selected.cursor = 2;
            let buffer = draw_with(&selected);
            // Cell 11 is the second half of the wide character, never redrawn.
            let mut columns = (0..30).filter(|&x| x != 11);
            assert!(columns.all(|x| buffer[(x, 2)].bg == theme.selection));
        }
    }

    #[test]
    fn paints_tokens_over_the_tints() {
        let mut diff = view("@@ -1,2 +1,2 @@\n let a;\n-let old;\n+let new;");
        diff.tokens = vec![
            vec![],
            vec![(0..3, Token::Keyword)],
            vec![(0..3, Token::Keyword), (4..7, Token::String)],
            vec![(0..3, Token::Keyword), (4..7, Token::String)],
        ];
        let render = |diff: &DiffView, theme: &Theme| {
            let mut term = Terminal::new(TestBackend::new(30, 4)).unwrap();
            let mut diff = diff.clone();
            // Keep the selection off the rows under test.
            diff.cursor = 0;
            term.draw(|f| draw(f, &diff, &[], theme, f.area())).unwrap();
            term.backend().buffer().clone()
        };

        let theme = Theme::parse("octo").unwrap();
        let buffer = render(&diff, &theme);
        let keyword = theme.syntax(Token::Keyword).unwrap();
        let string = theme.syntax(Token::String).unwrap();
        // Gutter, number and sign take six columns.
        assert_eq!(buffer[(6, 1)].fg, keyword);
        assert_eq!(buffer[(6, 1)].bg, theme.base);
        assert_eq!(buffer[(10, 1)].fg, theme.text);
        for (y, color) in [(2, theme.error), (3, theme.ok)] {
            assert_eq!(buffer[(6, y)].fg, keyword);
            assert_eq!(buffer[(6, y)].bg, theme.tint(color, ROW_TINT).unwrap());
            let word = &buffer[(10, y)];
            assert_eq!(word.fg, string);
            assert_eq!(word.bg, theme.tint(color, WORD_TINT).unwrap());
            assert!(word.modifier.contains(Modifier::BOLD));
        }

        let mut plain = diff.clone();
        plain.tokens.clear();
        let theme = Theme::default();
        assert_eq!(render(&diff, &theme), render(&plain, &theme));
    }

    #[test]
    fn ignores_tokens_off_a_char_boundary() {
        let mut diff = view("@@ -0,0 +1 @@\n+修");
        diff.tokens = vec![vec![], vec![(1..2, Token::Keyword), (0..99, Token::String)]];
        let line = diff.lines[1].clone();
        let spans = row(&diff, 1, Some(1), &line, &Theme::parse("octo").unwrap());
        assert_eq!(spans.last().unwrap().content, "修");
    }

    /// `patch` side by side, as the app would show it.
    fn split(patch: &str) -> DiffView {
        let mut diff = view(patch);
        diff.split = true;
        let parsed = &diff.parsed;
        diff.visible.retain(|row| {
            parsed.rows[*row].kind != RowKind::Added || !parsed.partner.contains_key(row)
        });
        diff
    }

    #[test]
    fn split_puts_a_pair_on_one_row() {
        let diff = split("@@ -7 +12 @@\n-old\n+new");
        assert_eq!(
            drawn(&diff, 42),
            ["     ⋯", "   7 -old            │ 12 +new"]
        );
    }

    #[test]
    fn split_leaves_the_other_side_of_an_unpaired_removed_row_blank() {
        let diff = split("@@ -1,3 +1 @@\n-a\n-b\n-c\n+A");
        assert_eq!(
            drawn(&diff, 42)[1..],
            [
                "   1 -a              │  1 +A",
                "   2 -b              │",
                "   3 -c              │",
            ]
        );
    }

    #[test]
    fn split_leaves_the_other_side_of_an_unpaired_added_row_blank() {
        let diff = split("@@ -1 +1,2 @@\n-a\n+A\n+B");
        assert_eq!(
            drawn(&diff, 42)[1..],
            [
                "   1 -a              │  1 +A",
                "                     │  2 +B",
            ]
        );
    }

    #[test]
    fn split_shows_context_on_both_sides() {
        let diff = split("@@ -4 +9 @@\n same");
        assert_eq!(drawn(&diff, 42)[1], "   4  same           │  9  same");
    }

    #[test]
    fn split_truncates_a_long_line() {
        let diff = split("@@ -1 +1 @@\n-abcdefghijklmnopqrstuvwxyz\n+\t修修修修修修修修");
        let row = drawn(&diff, 42).remove(1);
        let (left, right) = row.split_once('│').unwrap();
        assert_eq!(left, "   1 -abcdefghijklmn…");
        assert!(right.starts_with("  1 +    修"), "{row}");
        assert!(right.ends_with('…'), "{row}");
        // Too narrow for anything: still no panic.
        for columns in 1..12 {
            drawn(&diff, columns);
        }
    }

    #[test]
    fn split_tints_each_side_by_itself() {
        let diff = split("@@ -1,2 +1 @@\n-a\n-b\n+A");
        let theme = Theme::parse("octo").unwrap();
        let mut term = Terminal::new(TestBackend::new(42, 3)).unwrap();
        term.draw(|f| draw(f, &diff, &[], &theme, f.area()))
            .unwrap();
        let buffer = term.backend().buffer();
        assert_eq!(
            buffer[(20, 2)].bg,
            theme.tint(theme.error, ROW_TINT).unwrap()
        );
        assert_eq!(buffer[(21, 2)].fg, theme.border);
        assert_eq!(buffer[(30, 2)].bg, theme.base);
    }

    #[test]
    fn line_counts_win_over_long_paths() {
        let long = "some/very/long/directory/name/file.rs";
        let diff = view(&format!(
            "diff --git a/{long} b/{long}\n@@ -1 +1 @@\n-a\n+b"
        ));
        assert_eq!(drawn(&diff, 24)[0], " ▾ …/name/file.rs  +1 −1");

        let renamed = view(&format!(
            "diff --git a/{long} b/new/{long}\nrename from {long}\nrename to new/{long}"
        ));
        let row = &drawn(&renamed, 40)[0];
        assert!(row.ends_with("file.rs  +0 −0"), "{row}");
        assert!(row.contains("  from …"), "{row}");
        assert!(width(row) <= 40, "{row}");
    }
}
