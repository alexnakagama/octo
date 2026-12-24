//! The theme picker.

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::App;
use super::modes::{Action, Mode};
use crate::theme::NamedTheme;
use crate::toast::ToastKind;

impl App {
    /// Opens the theme picker on the theme in use, and asks for the custom
    /// themes as they are now.
    pub(super) fn open_theme_pick(&mut self) -> Vec<Action> {
        self.select_saved_theme();
        vec![Action::LoadThemes]
    }

    fn select_saved_theme(&mut self) {
        let selected = self
            .themes()
            .position(|(name, _)| name == self.saved_theme_name)
            .unwrap_or(0);
        self.mode = Mode::ThemePick { selected };
    }

    /// Takes the custom themes asked for by [`Action::LoadThemes`]. After an
    /// error the old ones stay.
    pub(crate) fn themes_loaded(&mut self, result: Result<Vec<NamedTheme>, String>) {
        let themes = match result {
            Ok(themes) => themes,
            Err(e) => {
                let text = format!("themes not reloaded: {e}");
                return self.toast(text, ToastKind::Warn, None);
            }
        };
        self.custom_themes = themes;
        let saved = self.custom_themes.iter();
        if let Some(saved) = { saved }.find(|t| t.name == self.saved_theme_name) {
            self.saved_theme = saved.theme;
        }
        if let Mode::ThemePick { .. } = self.mode {
            self.select_saved_theme();
        }
    }

    /// Moves the theme picker's selection by `delta` rows, stopping at the ends.
    pub(super) fn theme_move(&mut self, selected: usize, delta: isize) {
        let last = self.themes().count().saturating_sub(1);
        self.mode = Mode::ThemePick {
            selected: selected.saturating_add_signed(delta).min(last),
        };
    }

    pub(super) fn apply_theme(&mut self, index: usize) -> Vec<Action> {
        let picked = self.themes().nth(index);
        let Some((name, theme)) = picked.map(|(name, theme)| (name.to_owned(), theme)) else {
            return Vec::new();
        };
        self.saved_theme = theme;
        self.saved_theme_name.clone_from(&name);
        self.mode = Mode::Normal;
        vec![Action::SaveTheme(name)]
    }

    /// Says how saving the theme named by [`Action::SaveTheme`] went.
    pub(crate) fn theme_saved(&mut self, name: &str, result: Result<(), String>) {
        match result {
            Ok(()) => self.set_flash(format!("theme: {name}")),
            Err(e) => self.set_flash(format!("theme not saved: {e}")),
        }
    }

    pub(super) fn on_key_theme_pick(&mut self, key: KeyEvent, selected: usize) -> Vec<Action> {
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.theme_move(selected, 1),
            KeyCode::Up | KeyCode::Char('k') => self.theme_move(selected, -1),
            KeyCode::Enter => return self.apply_theme(selected),
            KeyCode::Esc | KeyCode::Char('q' | 't') => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }
}
