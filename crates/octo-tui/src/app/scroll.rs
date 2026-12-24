//! Scroll mode and search.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::App;
use super::modes::{Action, Mode};
use crate::mirror::PaneMirror;
use crate::search::{Hit, Query, Search};

/// Makes `hits[found]` the current match of `search`. A visible match doesn't
/// move the view; otherwise it is centered.
fn show_match(mirror: &mut PaneMirror, search: &mut Search, hits: &[Hit], found: Option<usize>) {
    search.current = None;
    search.count = Some(found.map_or((0, 0), |i| (hits.len() - i, hits.len())));
    let Some(hit) = found.map(|i| hits[i]) else {
        return;
    };
    let history = mirror.scrollback_len();
    let rows = mirror.screen().size().0.get();
    let top = history - mirror.scroll_offset();
    if !(top..top + usize::from(rows)).contains(&hit.line) {
        let top = hit.line.saturating_sub(usize::from(rows / 2));
        mirror.scroll_to(history.saturating_sub(top));
    }
    let row = hit.line - (history - mirror.scroll_offset());
    search.current = u16::try_from(row).ok().map(|row| (row, hit.col));
}

impl App {
    /// Scrolls the focused pane by `lines` (positive is older). Does nothing
    /// outside scroll mode.
    pub fn on_scroll(&mut self, lines: isize) -> Vec<Action> {
        if self.mode == Mode::Scroll {
            self.forget_match();
            if let Some(mirror) = self.focused_mirror_mut() {
                mirror.scroll_by(lines);
            }
        }
        Vec::new()
    }

    pub(super) fn focused_mirror_mut(&mut self) -> Option<&mut PaneMirror> {
        let id = self.focused?;
        self.entry_mut(id).map(|e| &mut e.mirror)
    }

    /// Returns to the live screen and releases the mouse.
    pub(super) fn leave_scroll(&mut self) -> Vec<Action> {
        self.mode = Mode::Normal;
        self.search = None;
        if let Some(mirror) = self.focused_mirror_mut() {
            mirror.scroll_to(0);
        }
        if self.mouse {
            Vec::new()
        } else {
            vec![Action::SetMouseCapture(false)]
        }
    }

    /// A key while the search text is being typed.
    fn on_key_search(&mut self, key: KeyEvent) {
        let Some(search) = self.search.as_mut() else {
            return;
        };
        match key.code {
            KeyCode::Enter if search.text.is_empty() => self.search = None,
            KeyCode::Enter => search.typing = false,
            KeyCode::Esc => {
                let origin = search.origin;
                self.search = None;
                if let Some(mirror) = self.focused_mirror_mut() {
                    mirror.scroll_to(origin);
                }
            }
            KeyCode::Backspace => {
                if search.text.pop().is_some() {
                    self.search_again();
                }
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                search.text.push(c);
                self.search_again();
            }
            _ => {}
        }
    }

    /// Jumps to the nearest match at or above the bottom of the view the search
    /// started from, wrapping around. Without one, goes back to that view.
    pub(super) fn search_again(&mut self) {
        let Some(mut search) = self.search.take() else {
            return;
        };
        search.query = Query::new(&search.text);
        search.current = None;
        search.count = None;
        if let Some(mirror) = self.focused_mirror_mut() {
            mirror.scroll_to(search.origin);
            if let Some(query) = &search.query {
                let hits = mirror.find(query);
                let history = mirror.scrollback_len();
                let rows = mirror.screen().size().0.get();
                let bottom = history - mirror.scroll_offset() + usize::from(rows) - 1;
                let found = hits
                    .iter()
                    .rposition(|hit| hit.line <= bottom)
                    .or_else(|| hits.len().checked_sub(1));
                show_match(mirror, &mut search, &hits, found);
            }
        }
        self.search = Some(search);
    }

    /// Moves to the next older match, or the next newer one, wrapping around.
    /// Without a current match it goes on from the view.
    fn search_next(&mut self, older: bool) {
        let Some(mut search) = self.search.take() else {
            return;
        };
        if let Some(mirror) = self.focused_mirror_mut()
            && let Some(query) = &search.query
        {
            let hits = mirror.find(query);
            let top = mirror.scrollback_len() - mirror.scroll_offset();
            let bottom = top + usize::from(mirror.screen().size().0.get()) - 1;
            let current = search
                .current
                .map(|(row, col)| (top + usize::from(row), col));
            let found = if older {
                hits.iter()
                    .rposition(|hit| match current {
                        Some(current) => (hit.line, hit.col) < current,
                        None => hit.line <= bottom,
                    })
                    .or_else(|| hits.len().checked_sub(1))
            } else {
                hits.iter()
                    .position(|hit| match current {
                        Some(current) => (hit.line, hit.col) > current,
                        None => hit.line >= top,
                    })
                    .or_else(|| (!hits.is_empty()).then_some(0))
            };
            show_match(mirror, &mut search, &hits, found);
        }
        self.search = Some(search);
    }

    /// The view moved under the current match; the query stays.
    pub(super) fn forget_match(&mut self) {
        if let Some(search) = self.search.as_mut() {
            search.current = None;
            search.count = None;
        }
    }

    pub(super) fn on_key_scroll(&mut self, key: KeyEvent) -> Vec<Action> {
        if self.search.as_ref().is_some_and(|s| s.typing) {
            self.on_key_search(key);
            return Vec::new();
        }
        let page = self
            .focused_entry()
            .map_or(1, |e| e.mirror.screen().size().0.get() as isize);
        match key.code {
            KeyCode::PageUp => return self.on_scroll(page),
            KeyCode::PageDown => return self.on_scroll(-page),
            KeyCode::Up | KeyCode::Char('k') => return self.on_scroll(1),
            KeyCode::Down | KeyCode::Char('j') => return self.on_scroll(-1),
            KeyCode::Char('g') => {
                self.forget_match();
                if let Some(mirror) = self.focused_mirror_mut() {
                    mirror.scroll_to(mirror.scrollback_len());
                }
            }
            KeyCode::Char('G') => {
                self.forget_match();
                if let Some(mirror) = self.focused_mirror_mut() {
                    mirror.scroll_to(0);
                }
            }
            KeyCode::Char('/') => {
                let origin = self.focused_mirror_mut().map_or(0, |m| m.scroll_offset());
                self.search = Some(Search {
                    typing: true,
                    origin,
                    ..Search::default()
                });
            }
            KeyCode::Char('n') => self.search_next(true),
            KeyCode::Char('N') => self.search_next(false),
            KeyCode::Esc if self.search.is_some() => self.search = None,
            KeyCode::Esc | KeyCode::Char('q') => return self.leave_scroll(),
            _ => {}
        }
        Vec::new()
    }
}
