//! The list of workspaces and their agents.

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::App;
use super::modes::{Action, Mode, NavRow};

impl App {
    /// Navigator rows: each workspace followed by its panes, in id order.
    pub fn navigator_rows(&self) -> Vec<NavRow> {
        let mut rows = Vec::new();
        for ws in &self.workspaces {
            rows.push(NavRow::Workspace(ws.id));
            rows.extend(
                self.panes
                    .iter()
                    .filter(|p| p.info.workspace == ws.id)
                    .map(|p| NavRow::Pane(p.info.id)),
            );
        }
        rows
    }

    /// Moves the navigator's selection by `delta` rows, stopping at the ends.
    pub(super) fn navigator_move(&mut self, selected: NavRow, delta: isize) {
        let rows = self.navigator_rows();
        let at = rows.iter().position(|&r| r == selected).unwrap_or(0);
        let next = at
            .saturating_add_signed(delta)
            .min(rows.len().saturating_sub(1));
        if let Some(&selected) = rows.get(next) {
            self.mode = Mode::Navigator { selected };
        }
    }

    /// Closes the navigator and goes to `row`.
    pub(super) fn navigator_pick(&mut self, row: NavRow) {
        self.mode = Mode::Normal;
        match row {
            NavRow::Workspace(id) => self.switch_workspace(id),
            NavRow::Pane(id) => self.show(id),
        }
    }

    pub(super) fn on_key_navigator(&mut self, key: KeyEvent, selected: NavRow) -> Vec<Action> {
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.navigator_move(selected, 1),
            KeyCode::Up | KeyCode::Char('k') => self.navigator_move(selected, -1),
            KeyCode::Enter => self.navigator_pick(selected),
            KeyCode::Esc | KeyCode::Char('q' | 'g') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }
}
