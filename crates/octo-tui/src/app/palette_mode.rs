//! The command palette.

use octo_protocol::WorkspaceId;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::App;
use super::modes::{Action, Mode, Pending};
use crate::commands::Command;
use crate::palette;
use crate::palette::{PaletteLine, PaletteRow};

impl App {
    /// What the palette lists for [`App::input`]: agents, the one needing
    /// attention first and the focused one last, then workspaces and commands.
    /// A query reorders them by how well they match.
    pub fn palette_lines(&self) -> Vec<PaletteLine> {
        let query = self.input.as_str();
        let workspace_name = |id: WorkspaceId| {
            let ws = self.workspaces.iter().find(|w| w.id == id);
            ws.map_or("", |w| w.name.as_str())
        };
        let mut order = self.attention_order();
        order.sort_by_key(|&id| Some(id) == self.focused);
        let agents = order
            .into_iter()
            .filter_map(|id| {
                let info = &self.panes.iter().find(|p| p.info.id == id)?.info;
                let fields = [
                    info.name.as_str(),
                    workspace_name(info.workspace),
                    info.branch.as_deref().unwrap_or_default(),
                ];
                Some((palette::score(query, &fields)?, PaletteRow::Pane(id)))
            })
            .collect();
        let workspaces = self
            .workspaces
            .iter()
            .filter_map(|w| {
                let score = palette::score(query, &[&w.name])?;
                Some((score, PaletteRow::Workspace(w.id)))
            })
            .collect();
        let review = self
            .focused_entry()
            .is_some_and(|e| e.info.branch.is_some());
        let queued = self
            .focused_entry()
            .is_some_and(|e| !e.info.queued.is_empty());
        let commands = Command::all(review)
            .filter(|&c| queued || c != Command::ClearQueue)
            .filter_map(|c| {
                let score = palette::score(query, &[c.title()])?;
                Some((score, PaletteRow::Command(c)))
            })
            .collect();
        palette::arrange(vec![
            ("Agents", agents),
            ("Workspaces", workspaces),
            ("Commands", commands),
        ])
    }

    /// The palette's lines without the headings.
    fn palette_rows(&self) -> Vec<PaletteRow> {
        self.palette_lines()
            .into_iter()
            .filter_map(|line| match line {
                PaletteLine::Row(row) => Some(row),
                PaletteLine::Heading(_) => None,
            })
            .collect()
    }

    pub(super) fn open_palette(&mut self) {
        self.input.clear();
        self.palette_select_first();
    }

    pub(super) fn close_palette(&mut self) {
        self.mode = Mode::Normal;
        self.input.clear();
    }

    pub(super) fn palette_select_first(&mut self) {
        self.mode = Mode::Palette {
            selected: self.palette_rows().first().copied(),
        };
    }

    /// Moves the palette's selection by `delta` rows, stopping at the ends. A
    /// selection that is gone goes back to the first row.
    pub(super) fn palette_move(&mut self, selected: Option<PaletteRow>, delta: isize) {
        let rows = self.palette_rows();
        let next = rows
            .iter()
            .position(|&r| Some(r) == selected)
            .map_or(0, |at| at.saturating_add_signed(delta))
            .min(rows.len().saturating_sub(1));
        self.mode = Mode::Palette {
            selected: rows.get(next).copied(),
        };
    }

    /// Closes the palette and goes to `row`, or runs it.
    pub(super) fn palette_pick(&mut self, row: PaletteRow) -> Vec<Action> {
        self.mode = Mode::Normal;
        // Commands that prompt start from their own text, not the query.
        self.input.clear();
        match row {
            PaletteRow::Pane(id) => self.show(id),
            PaletteRow::Workspace(id) => self.switch_workspace(id),
            // Unlike the key, a row is easy to pick by mistake: ask first.
            PaletteRow::Command(Command::Close) => {
                if let Some(pane) = self.focused {
                    self.mode = Mode::Confirm(Pending::ClosePane(pane));
                }
            }
            PaletteRow::Command(command) => return self.run_command(command),
        }
        Vec::new()
    }

    pub(super) fn on_key_palette(
        &mut self,
        key: KeyEvent,
        selected: Option<PaletteRow>,
    ) -> Vec<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Down => self.palette_move(selected, 1),
            KeyCode::Up => self.palette_move(selected, -1),
            KeyCode::Char('n') if ctrl => self.palette_move(selected, 1),
            KeyCode::Char('p') if ctrl => self.palette_move(selected, -1),
            KeyCode::Enter => {
                // Never act on a row the user didn't see selected.
                match selected.filter(|row| self.palette_rows().contains(row)) {
                    Some(row) => return self.palette_pick(row),
                    None => self.palette_select_first(),
                }
            }
            KeyCode::Esc => self.close_palette(),
            KeyCode::Backspace => {
                self.input.pop();
                self.palette_select_first();
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.input.push(c);
                self.palette_select_first();
            }
            _ => {}
        }
        Vec::new()
    }
}
