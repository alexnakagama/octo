//! The issue picker: which open GitHub issues to start agents on.

use std::collections::BTreeSet;

use octo_protocol::IssueSummary;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph};

use crate::palette;
use crate::theme::Theme;
use crate::view::{truncate, truncate_start, width};

/// The picker's state: the issues, what has been typed and what is chosen.
/// Issues are chosen by number, so filtering doesn't lose them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuePicker {
    issues: Vec<IssueSummary>,
    query: String,
    /// Indexes [`IssuePicker::visible`].
    selected: usize,
    chosen: BTreeSet<u64>,
    loading: bool,
    /// Where the issues were listed, so their agents start in that repository.
    folder: Option<String>,
}

impl IssuePicker {
    /// A picker waiting for the issues of the repository at `folder`.
    pub fn new(folder: Option<String>) -> Self {
        Self {
            folder,
            issues: Vec::new(),
            query: String::new(),
            selected: 0,
            chosen: BTreeSet::new(),
            loading: true,
        }
    }

    pub fn set_issues(&mut self, issues: Vec<IssueSummary>) {
        self.issues = issues;
        self.selected = 0;
        self.loading = false;
    }

    pub fn folder(&self) -> Option<&str> {
        self.folder.as_deref()
    }

    pub fn loading(&self) -> bool {
        self.loading
    }

    /// The issues matching the query, in GitHub's order.
    pub fn visible(&self) -> Vec<&IssueSummary> {
        self.issues
            .iter()
            .filter(|issue| {
                let number = format!("#{}", issue.number);
                let mut fields = vec![number.as_str(), issue.title.as_str()];
                fields.extend(issue.labels.iter().map(String::as_str));
                palette::score(&self.query, &fields).is_some()
            })
            .collect()
    }

    /// Chooses the highlighted issue, or lets it go.
    pub fn toggle(&mut self) {
        let Some(number) = self.highlighted() else {
            return;
        };
        if !self.chosen.remove(&number) {
            self.chosen.insert(number);
        }
    }

    /// Moves the highlight by `delta` rows, stopping at the ends.
    pub fn move_by(&mut self, delta: i32) {
        let last = self.visible().len().saturating_sub(1);
        let delta = isize::try_from(delta).unwrap_or(0);
        self.selected = self.selected.saturating_add_signed(delta).min(last);
    }

    pub fn type_char(&mut self, c: char) {
        self.query.push(c);
        self.selected = 0;
    }

    pub fn backspace(&mut self) {
        self.query.pop();
        self.selected = 0;
    }

    /// The issues to start: the chosen ones, or else the highlighted one.
    pub fn picked(&self) -> Vec<u64> {
        if self.chosen.is_empty() {
            self.highlighted().into_iter().collect()
        } else {
            self.chosen.iter().copied().collect()
        }
    }

    fn highlighted(&self) -> Option<u64> {
        self.visible().get(self.selected).map(|issue| issue.number)
    }

    /// Draws the query and the list below it into `area`, inside any border.
    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let [input, list] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
        let room = usize::from(input.width).saturating_sub(3);
        let typed = format!(" {}▏", truncate_start(&self.query, room));
        f.render_widget(Paragraph::new(typed), input);

        let visible = self.visible();
        let empty = if self.loading {
            Some(" loading issues…")
        } else if self.issues.is_empty() {
            Some(" no open issues")
        } else if visible.is_empty() {
            Some(" no matches")
        } else {
            None
        };
        if let Some(text) = empty {
            f.render_widget(Paragraph::new(text).fg(theme.muted), list);
            return;
        }
        let columns = usize::from(list.width);
        let items: Vec<ListItem> = visible
            .iter()
            .map(|issue| ListItem::new(self.row(issue, columns, theme)))
            .collect();
        let mut state = ListState::default().with_selected(Some(self.selected));
        let widget = List::new(items).highlight_style(Style::default().bg(theme.selection).bold());
        f.render_stateful_widget(widget, list, &mut state);
    }

    /// `● #N title  labels`, cut to `columns`.
    fn row(&self, issue: &IssueSummary, columns: usize, theme: &Theme) -> Line<'static> {
        let mark = if self.chosen.contains(&issue.number) {
            " ● "
        } else {
            "   "
        };
        let number = format!("#{} ", issue.number);
        let room = columns.saturating_sub(width(mark) + width(&number));
        let title = truncate(&issue.title, room);
        let labels = truncate(
            &issue.labels.join(", "),
            room.saturating_sub(width(&title) + 2),
        );
        Line::from(vec![
            Span::styled(mark, Style::default().fg(theme.accent)),
            Span::styled(number, Style::default().fg(theme.muted)),
            Span::raw(title),
            Span::styled(format!("  {labels}"), Style::default().fg(theme.muted)),
        ])
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    fn issue(number: u64, title: &str, labels: &[&str]) -> IssueSummary {
        IssueSummary {
            number,
            title: title.into(),
            labels: labels.iter().map(|&l| l.into()).collect(),
            assignees: Vec::new(),
            updated: String::new(),
        }
    }

    fn picker() -> IssuePicker {
        let mut picker = IssuePicker::new(None);
        picker.set_issues(vec![
            issue(142, "Fix login redirect", &["bug"]),
            issue(150, "Dark mode", &["feature", "ui"]),
        ]);
        picker
    }

    fn numbers(picker: &IssuePicker) -> Vec<u64> {
        picker.visible().iter().map(|i| i.number).collect()
    }

    fn screen(picker: &IssuePicker) -> String {
        let mut terminal = Terminal::new(TestBackend::new(48, 4)).unwrap();
        terminal
            .draw(|f| picker.draw(f, f.area(), &Theme::default()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        buffer.content().iter().map(|c| c.symbol()).collect()
    }

    #[test]
    fn the_query_filters_by_number_title_and_labels() {
        for (query, expected) in [("142", 142), ("login", 142), ("feature", 150)] {
            let mut p = picker();
            query.chars().for_each(|c| p.type_char(c));
            assert_eq!(numbers(&p), [expected], "{query}");
        }
    }

    #[test]
    fn chosen_issues_survive_filtering() {
        let mut p = picker();
        p.toggle();
        p.type_char('d');
        p.type_char('a');
        p.toggle();
        assert_eq!(p.picked(), [142, 150]);
        p.toggle();
        assert_eq!(p.picked(), [142]);
    }

    #[test]
    fn the_highlighted_issue_is_picked_when_none_is_chosen() {
        let mut p = picker();
        p.move_by(5);
        assert_eq!(p.picked(), [150]);
        p.move_by(-5);
        assert_eq!(p.picked(), [142]);
        p.type_char('z');
        p.type_char('z');
        p.toggle();
        assert!(p.picked().is_empty());
    }

    #[test]
    fn rows_show_number_title_labels_and_mark() {
        let mut p = picker();
        p.toggle();
        let shown = screen(&p);
        assert!(shown.contains("● #142 Fix login redirect  bug"), "{shown}");
        assert!(shown.contains("#150 Dark mode  feature, ui"), "{shown}");
    }

    #[test]
    fn loading_and_empty_states() {
        let mut p = IssuePicker::new(None);
        assert!(screen(&p).contains("loading issues…"));
        p.set_issues(Vec::new());
        assert!(screen(&p).contains("no open issues"));
        let mut p = picker();
        p.type_char('z');
        p.type_char('z');
        assert!(screen(&p).contains("no matches"));
    }
}
