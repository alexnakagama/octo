//! The menus of agents and workspaces, and the text prompts.

use octo_protocol::{ClientMsg, PaneId};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::App;
use super::modes::{Action, MenuFor, Mode, Pending, PromptFor};

/// Where closing a prompt goes: a comment returns to the diff it is on.
fn prompt_closed(what: PromptFor) -> Mode {
    match what {
        PromptFor::Comment => Mode::Diff,
        PromptFor::Rename(_) | PromptFor::RenamePane(_) | PromptFor::PullRequest(_) => Mode::Normal,
    }
}

impl App {
    pub(super) fn on_key_menu(
        &mut self,
        key: KeyEvent,
        on: MenuFor,
        selected: usize,
    ) -> Vec<Action> {
        let last = self.menu_items(on).len() - 1;
        let pick = match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.mode = Mode::Menu {
                    on,
                    selected: selected.saturating_sub(1),
                };
                return Vec::new();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.mode = Mode::Menu {
                    on,
                    selected: (selected + 1).min(last),
                };
                return Vec::new();
            }
            KeyCode::Enter => selected,
            KeyCode::Char('r') => 0,
            KeyCode::Char('p') if matches!(on, MenuFor::Pane { .. }) => 1,
            // Close is the last entry of both menus.
            KeyCode::Char('c') => last,
            KeyCode::Esc | KeyCode::Char('q') => {
                self.mode = Mode::Normal;
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        self.menu_pick(on, pick)
    }

    /// Opens the menu for `on`, leaving scroll mode or the diff view first.
    pub(super) fn open_menu(&mut self, on: MenuFor) -> Vec<Action> {
        let actions = if self.mode == Mode::Scroll {
            self.leave_scroll()
        } else {
            Vec::new()
        };
        if self.reviewed_pane().is_some() {
            self.leave_review();
        }
        self.mode = Mode::Menu { on, selected: 0 };
        actions
    }

    /// The entries of [`Mode::Menu`] for `on`, in order.
    pub fn menu_items(&self, on: MenuFor) -> &'static [&'static str] {
        match on {
            MenuFor::Workspace(_) => &["Rename", "Close"],
            MenuFor::Pane { pane, .. } if self.is_pinned(pane) => &["Rename", "Unpin", "Close"],
            MenuFor::Pane { .. } => &["Rename", "Pin", "Close"],
        }
    }

    fn is_pinned(&self, pane: PaneId) -> bool {
        self.panes
            .iter()
            .any(|p| p.info.id == pane && p.info.pinned)
    }

    /// Asks the daemon to pin `pane`, or to unpin it if it is pinned.
    pub(super) fn toggle_pin(&self, pane: PaneId) -> Vec<Action> {
        let pinned = !self.is_pinned(pane);
        vec![Action::Send(ClientMsg::PinPane { pane, pinned })]
    }

    /// Runs entry `i` of [`App::menu_items`] for `on`.
    pub(super) fn menu_pick(&mut self, on: MenuFor, i: usize) -> Vec<Action> {
        self.mode = Mode::Normal;
        match (i, on) {
            (0, MenuFor::Pane { pane, .. }) => self.prompt_rename_pane(pane),
            (1, MenuFor::Pane { pane, .. }) => return self.toggle_pin(pane),
            (2, MenuFor::Pane { pane, .. }) => self.mode = Mode::Confirm(Pending::ClosePane(pane)),
            (0, MenuFor::Workspace(workspace)) => {
                // Start from the current name, so a small fix is a small edit.
                self.input = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == workspace)
                    .map(|w| w.name.clone())
                    .unwrap_or_default();
                self.mode = Mode::Prompt(PromptFor::Rename(workspace));
            }
            (1, MenuFor::Workspace(workspace)) => {
                if self.workspaces.len() < 2 {
                    self.set_flash("can't close the last workspace");
                } else {
                    self.mode = Mode::Confirm(Pending::CloseWorkspace(workspace));
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Asks for a new name for `pane`, starting from the current one.
    pub(super) fn prompt_rename_pane(&mut self, pane: PaneId) {
        if let Some(entry) = self.panes.iter().find(|p| p.info.id == pane) {
            self.input = entry.info.name.clone();
            self.mode = Mode::Prompt(PromptFor::RenamePane(pane));
        }
    }

    /// Edits [`App::input`]; Enter applies it, Esc drops it.
    pub(super) fn on_key_prompt(&mut self, key: KeyEvent, what: PromptFor) -> Vec<Action> {
        match key.code {
            KeyCode::Esc => self.mode = prompt_closed(what),
            KeyCode::Enter => {
                self.mode = prompt_closed(what);
                let text = std::mem::take(&mut self.input);
                let text = text.trim();
                match what {
                    PromptFor::Rename(workspace) if !text.is_empty() => {
                        return vec![Action::Send(ClientMsg::RenameWorkspace {
                            workspace,
                            name: text.to_owned(),
                        })];
                    }
                    PromptFor::RenamePane(pane) => {
                        let unchanged = self
                            .panes
                            .iter()
                            .find(|p| p.info.id == pane)
                            .is_none_or(|p| p.info.name == text);
                        if !text.is_empty() && !unchanged {
                            return vec![Action::Send(ClientMsg::RenamePane {
                                pane,
                                name: text.to_owned(),
                            })];
                        }
                    }
                    PromptFor::Rename(_) => {}
                    PromptFor::Comment => self.save_comment(text),
                    PromptFor::PullRequest(pane) if !text.is_empty() => {
                        return vec![self.open_pr(pane, Some(text.to_owned()))];
                    }
                    PromptFor::PullRequest(_) => {}
                }
            }
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.input.push(c);
            }
            _ => {}
        }
        Vec::new()
    }
}
