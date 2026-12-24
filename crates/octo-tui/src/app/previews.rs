//! The catch-up view and the help screen.

use octo_protocol::{CatchUp, PaneId};
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::App;
use super::modes::{Action, CatchUpView, Mode};
use crate::catch_up;

impl App {
    /// Shows the summary we asked for, unless the user has since moved on.
    pub(super) fn open_catch_up(&mut self, pane: PaneId, data: CatchUp) {
        if self.mode != Mode::Normal || self.focused != Some(pane) {
            return;
        }
        self.catch_up = Some(CatchUpView {
            pane,
            data,
            scroll: 0,
        });
        self.mode = Mode::CatchUp;
    }

    pub(super) fn scroll_catch_up(&mut self, delta: isize) {
        let (cols, rows) = self.preview_size;
        let Some(view) = &self.catch_up else {
            return;
        };
        let Some(entry) = self.panes.iter().find(|p| p.info.id == view.pane) else {
            return;
        };
        let last = catch_up::rows(&view.data, &entry.info, cols.into())
            .len()
            .saturating_sub(rows.into());
        if let Some(view) = &mut self.catch_up {
            view.scroll = view.scroll.min(last).saturating_add_signed(delta).min(last);
        }
    }

    pub(super) fn on_key_catch_up(&mut self, key: KeyEvent) -> Vec<Action> {
        let page = isize::try_from(self.preview_size.1.max(1)).unwrap_or(1);
        match key.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => self.leave_review(),
            KeyCode::Down | KeyCode::Char('j') => self.scroll_catch_up(1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_catch_up(-1),
            KeyCode::PageDown => self.scroll_catch_up(page),
            KeyCode::PageUp => self.scroll_catch_up(-page),
            KeyCode::Home | KeyCode::Char('g') => self.scroll_catch_up(isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.scroll_catch_up(isize::MAX),
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn on_key_help(&mut self, key: KeyEvent, scroll: usize) -> Vec<Action> {
        let page = isize::try_from(self.help_bounds.1.max(1)).unwrap_or(1);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | '?') => self.mode = Mode::Normal,
            KeyCode::Down | KeyCode::Char('j') => self.scroll_help(scroll, 1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_help(scroll, -1),
            KeyCode::PageDown => self.scroll_help(scroll, page),
            KeyCode::PageUp => self.scroll_help(scroll, -page),
            KeyCode::Home | KeyCode::Char('g') => self.scroll_help(scroll, isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.scroll_help(scroll, isize::MAX),
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn scroll_help(&mut self, scroll: usize, delta: isize) {
        let last = self.help_bounds.0;
        self.mode = Mode::Help {
            scroll: scroll.min(last).saturating_add_signed(delta).min(last),
        };
    }
}
