//! The file activity view and the digest of what happened while away.

use octo_protocol::PaneInfo;
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::App;
use super::modes::{Action, Mode};
use crate::away::AwayRow;
use crate::files::FileRow;
use crate::{away, files};

impl App {
    /// File view rows, those of a workspace together and in the bar's order.
    pub fn file_rows(&self) -> Vec<FileRow> {
        let panes = self.panes.iter().map(|p| &p.info);
        let mut rows = files::rows(panes, octo_protocol::now_ms());
        rows.sort_by_key(|row| self.workspaces.iter().position(|w| w.id == row.workspace));
        rows
    }

    /// Selects `file` in the file view, if it is open and still lists it.
    pub(super) fn files_select(&mut self, file: &FileRow) {
        if !matches!(self.mode, Mode::Files { .. }) {
            return;
        }
        let found = self
            .file_rows()
            .iter()
            .position(|r| r.workspace == file.workspace && r.path == file.path);
        if let Some(selected) = found {
            self.mode = Mode::Files { selected };
        }
    }

    pub(super) fn on_key_files(&mut self, key: KeyEvent, selected: usize) -> Vec<Action> {
        let rows = self.file_rows();
        let last = rows.len().saturating_sub(1);
        // Rows age out, which can leave the selection past the end.
        let selected = selected.min(last);
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.files_move(selected, 1),
            KeyCode::Up | KeyCode::Char('k') => self.files_move(selected, -1),
            KeyCode::Enter => {
                if let Some(&(id, _)) = rows.get(selected).and_then(|r| r.agents.first()) {
                    self.show(id);
                }
                self.mode = Mode::Normal;
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('F') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn files_move(&mut self, selected: usize, by: isize) {
        let last = self.file_rows().len().saturating_sub(1);
        self.mode = Mode::Files {
            selected: selected.saturating_add_signed(by).min(last),
        };
    }

    /// The rows of the away list, as things stand now.
    pub fn away_rows(&self) -> Vec<AwayRow> {
        let Some(digest) = &self.away else {
            return Vec::new();
        };
        let panes: Vec<PaneInfo> = self.panes.iter().map(|p| p.info.clone()).collect();
        away::rows(digest, &panes)
    }

    /// Shows the away list at startup, if the user was gone for at least
    /// `min` minutes; 0 never shows it.
    pub fn open_away_at_startup(&mut self, min: u32) {
        let long_enough = self
            .away
            .as_ref()
            .is_some_and(|d| min > 0 && d.away_ms >= u64::from(min) * 60_000);
        if long_enough && self.mode == Mode::Normal && !self.away_rows().is_empty() {
            self.mode = Mode::Away { selected: 0 };
        }
    }

    pub(super) fn on_key_away(&mut self, key: KeyEvent, selected: usize) -> Vec<Action> {
        let rows = self.away_rows();
        // Rows can go, which can leave the selection past the end.
        let selected = selected.min(rows.len().saturating_sub(1));
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.away_move(selected, 1),
            KeyCode::Up | KeyCode::Char('k') => self.away_move(selected, -1),
            KeyCode::Enter => {
                if let Some(row) = rows.get(selected) {
                    self.show(row.pane);
                }
                self.mode = Mode::Normal;
            }
            KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn away_move(&mut self, selected: usize, by: isize) {
        let last = self.away_rows().len().saturating_sub(1);
        self.mode = Mode::Away {
            selected: selected.saturating_add_signed(by).min(last),
        };
    }
}
