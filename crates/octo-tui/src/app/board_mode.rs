//! The board view.

use octo_protocol::PaneId;
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::App;
use super::entry::is_shell;
use super::modes::{Action, Mode};
use crate::board::Column;
use crate::commands::Command;

impl App {
    pub(super) fn on_key_board(&mut self, key: KeyEvent, selected: Option<PaneId>) -> Vec<Action> {
        let selected = self.board_selected(selected);
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.board_move(selected, 0, 1),
            KeyCode::Up | KeyCode::Char('k') => self.board_move(selected, 0, -1),
            KeyCode::Left | KeyCode::Char('h') => self.board_move(selected, -1, 0),
            KeyCode::Right | KeyCode::Char('l') => self.board_move(selected, 1, 0),
            KeyCode::Enter => {
                if let Some(id) = selected {
                    self.show(id);
                    self.mode = Mode::Normal;
                }
            }
            KeyCode::Char(stage @ ('v' | 'm' | 'P' | 'f')) => {
                if let Some(id) = selected {
                    return self.board_stage(id, stage);
                }
            }
            KeyCode::Esc | KeyCode::Char('q' | 'B') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    /// Selects the card `across` non-empty columns and `down` rows away.
    pub(super) fn board_move(&mut self, selected: Option<PaneId>, across: isize, down: isize) {
        let columns = self.board_columns();
        let Some((mut column, mut row)) = columns.iter().enumerate().find_map(|(c, cards)| {
            let row = cards.iter().position(|&id| Some(id) == selected)?;
            Some((c, row))
        }) else {
            return;
        };
        if across != 0 {
            let filled = |c: &usize| !columns[*c].is_empty();
            let next = if across < 0 {
                (0..column).rev().find(filled)
            } else {
                (column + 1..columns.len()).find(filled)
            };
            column = next.unwrap_or(column);
        }
        row = row
            .saturating_add_signed(down)
            .min(columns[column].len() - 1);
        self.mode = Mode::Board {
            selected: Some(columns[column][row]),
        };
    }

    /// Runs the stage key `stage` on the agent of a card, leaving the board,
    /// unless the agent lacks what it acts on.
    fn board_stage(&mut self, id: PaneId, stage: char) -> Vec<Action> {
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == id) else {
            return Vec::new();
        };
        let (command, refusal) = match stage {
            'f' => (
                Command::FollowUp,
                info.pr
                    .is_none()
                    .then_some("this agent has no pull request"),
            ),
            _ => (
                match stage {
                    'v' => Command::Diff,
                    'm' => Command::Merge,
                    _ => Command::PullRequest,
                },
                info.branch
                    .is_none()
                    .then_some("this agent has no worktree"),
            ),
        };
        if let Some(refusal) = refusal {
            self.set_flash(refusal);
            return Vec::new();
        }
        self.show(id);
        self.mode = Mode::Normal;
        self.run_command(command)
    }

    /// The cards of each board column, the longest in its state first.
    pub fn board_columns(&self) -> [Vec<PaneId>; 5] {
        Column::ALL.map(|column| {
            let mut cards: Vec<_> = self
                .panes
                .iter()
                .filter(|p| p.column == Some(column))
                .map(|p| (p.info.state_since, p.info.id))
                .collect();
            cards.sort_unstable_by_key(|&(since, id)| (since, id.0));
            cards.into_iter().map(|(_, id)| id).collect()
        })
    }

    /// How many agents have no card on the board: idle ones, then exited.
    pub fn board_quiet(&self) -> (usize, usize) {
        let (exited, idle): (Vec<_>, Vec<_>) = self
            .panes
            .iter()
            .filter(|p| p.column.is_none() && !is_shell(&p.info))
            .partition(|p| p.info.state.is_exited());
        (idle.len(), exited.len())
    }

    /// The card selected on the board: `selected` while it has one, else the
    /// first card.
    pub fn board_selected(&self, selected: Option<PaneId>) -> Option<PaneId> {
        let columns = self.board_columns();
        let mut cards = columns.iter().flatten().copied();
        selected
            .filter(|&id| columns.iter().flatten().any(|&c| c == id))
            .or_else(|| cards.next())
    }
}
