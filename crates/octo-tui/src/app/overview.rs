//! The overview of all agents.

use octo_protocol::PaneId;
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::App;
use super::entry::is_plain_shell;
use super::modes::{Action, Mode};

impl App {
    /// Overview rows: the agents of [`Self::attention_order`], without the
    /// plain shells.
    pub fn overview_order(&self) -> Vec<PaneId> {
        let mut order = self.attention_order();
        order.retain(|&id| {
            self.panes
                .iter()
                .any(|p| p.info.id == id && !is_plain_shell(&p.info))
        });
        order
    }

    /// Every pane: waiting ones by age, then the rest by id.
    pub(super) fn attention_order(&self) -> Vec<PaneId> {
        let mut order = self.waiting_by_age();
        let mut rest: Vec<PaneId> = self
            .panes
            .iter()
            .map(|p| p.info.id)
            .filter(|id| !order.contains(id))
            .collect();
        rest.sort();
        order.extend(rest);
        order
    }

    /// Selects pane `id` in the overview, if it is open. When it doesn't list
    /// that pane, only keeps the selection on a card.
    pub(super) fn overview_select(&mut self, id: PaneId) {
        let Mode::Overview { selected } = self.mode else {
            return;
        };
        let order = self.overview_order();
        let last = order.len().saturating_sub(1);
        let at = order.iter().position(|&p| p == id);
        self.mode = Mode::Overview {
            selected: at.unwrap_or(selected.min(last)),
        };
    }

    pub(super) fn on_key_overview(&mut self, key: KeyEvent, selected: usize) -> Vec<Action> {
        let order = self.overview_order();
        let last = order.len().saturating_sub(1);
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.overview_move_rows(selected, 1),
            KeyCode::Up | KeyCode::Char('k') => self.overview_move_rows(selected, -1),
            KeyCode::Right | KeyCode::Char('l') => {
                self.mode = Mode::Overview {
                    selected: (selected + 1).min(last),
                };
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.mode = Mode::Overview {
                    selected: selected.saturating_sub(1).min(last),
                };
            }
            KeyCode::Enter => {
                if let Some(&id) = order.get(selected) {
                    self.show(id);
                }
                self.mode = Mode::Normal;
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('o') => self.mode = Mode::Normal,
            KeyCode::Char('r') => {
                if let Some(&id) = order.get(selected) {
                    self.open_reply(id);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Moves the overview selection one row down (`dir` > 0) or up.
    pub(super) fn overview_move_rows(&mut self, selected: usize, dir: isize) {
        let cols = self.overview_cols.max(1);
        let last = self.overview_order().len().saturating_sub(1);
        let selected = selected.min(last);
        let selected = if dir < 0 {
            selected.checked_sub(cols).unwrap_or(selected)
        } else if selected / cols < last / cols {
            // The last row may be shorter.
            (selected + cols).min(last)
        } else {
            selected
        };
        self.mode = Mode::Overview { selected };
    }
}
