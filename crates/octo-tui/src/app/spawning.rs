//! The new agent form, the issue picker and the welcome screen.

use octo_protocol::{ClientMsg, PaneId, SpawnRequest, paths};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::modes::{Action, Mode};
use super::{App, Launch};
use crate::issues::IssuePicker;
use crate::spawn::{Field, SpawnForm};
use crate::split::Dir;

impl App {
    /// Asks about the welcome screen's folder, once for as long as it stays.
    pub(super) fn request_launch(&mut self) {
        if !self.workspace_empty() {
            self.launch = None;
            return;
        }
        let Some(cwd) = self.default_folder() else {
            self.launch = None;
            return;
        };
        if self.launch.as_ref().is_some_and(|l| l.cwd == cwd) {
            return;
        }
        self.queued.extend([
            Action::Send(ClientMsg::RepoInfo { cwd: cwd.clone() }),
            Action::Send(ClientMsg::GithubInfo { cwd: cwd.clone() }),
        ]);
        self.launch = Some(Launch {
            cwd,
            repo: None,
            github: None,
        });
    }

    /// Brings back the form of a start that failed, unless the user is busy
    /// with something else. The error doesn't say which request it answers,
    /// so the oldest start still pending is taken to be it.
    pub(super) fn reopen_spawn(&mut self) {
        let Some(form) = self.sent_spawns.pop_front() else {
            return;
        };
        // A folder that Ctrl-N left in place was not typed since.
        let blank = |f: &SpawnForm| {
            f.task.is_empty() && f.name.is_none() && (f.folder.is_none() || f.folder == form.folder)
        };
        if self.mode == Mode::Normal || self.spawn.as_ref().is_some_and(blank) {
            self.spawn = Some(form);
            self.mode = Mode::Spawn;
        }
    }

    /// Opens the new agent form with the profile at index `profile` chosen,
    /// or says why there is none.
    pub(super) fn open_spawn(&mut self, profile: usize, split: Option<(PaneId, Dir)>) {
        if self.profiles.is_empty() {
            self.set_flash("the server offers no agent profiles");
        } else {
            // Opening the form asks again: the folder may have changed since.
            self.launch = None;
            self.spawn = Some(SpawnForm::new(
                profile,
                self.spawn_worktree,
                split,
                self.default_folder(),
            ));
            self.mode = Mode::Spawn;
        }
    }

    /// Where a new agent starts unless the form says otherwise: the focused
    /// pane's folder, else the workspace's, else the one octo was launched
    /// from.
    pub(crate) fn default_folder(&self) -> Option<String> {
        let pane = self
            .focused_entry()
            .filter(|p| p.info.workspace == self.current)
            .and_then(|p| {
                let cwd = p.info.cwd.as_deref()?;
                // From its own worktree, start in the repository instead.
                Some(match p.info.branch {
                    Some(_) => paths::main_repo(cwd),
                    None => cwd,
                })
            });
        let workspace = self
            .workspaces
            .iter()
            .find(|w| w.id == self.current)
            .and_then(|w| w.cwd.as_deref());
        pane.or(workspace)
            .or(self.cwd.as_deref())
            .map(str::to_owned)
    }

    /// The request to start the agent `form` describes in the current
    /// workspace.
    fn spawn_request(&self, form: &SpawnForm) -> Option<SpawnRequest> {
        let profile = self.profiles.get(form.profile)?;
        Some(SpawnRequest {
            cwd: form.folder(self.home.as_deref()),
            workspace: Some(self.current),
            worktree: form.worktree,
            name: form.name(),
            prompt: form.prompt(),
            ..SpawnRequest::profile(profile.clone())
        })
    }

    /// Opens the issue picker and asks for the issues of the repository a new
    /// agent would start in.
    pub(super) fn open_issues(&mut self) -> Vec<Action> {
        let cwd = self.default_folder();
        self.issues = Some(IssuePicker::new(cwd.clone()));
        self.mode = Mode::Issues;
        vec![Action::Send(ClientMsg::ListIssues { cwd })]
    }

    pub(super) fn close_issues(&mut self) {
        self.issues = None;
        self.mode = Mode::Normal;
    }

    /// Goes from the picker to the new agent form, with the issues attached.
    fn open_issue_spawn(&mut self) {
        let Some(picker) = &self.issues else {
            return;
        };
        let issues = picker.picked();
        if issues.is_empty() {
            return;
        }
        if self.profiles.is_empty() {
            self.set_flash("the server offers no agent profiles");
            return;
        }
        let folder = picker.folder().map(str::to_owned);
        self.issues = None;
        self.spawn = Some(SpawnForm::for_issues(0, folder, issues));
        self.mode = Mode::Spawn;
    }

    pub(super) fn on_key_issues(&mut self, key: KeyEvent) -> Vec<Action> {
        let Some(picker) = self.issues.as_mut() else {
            self.mode = Mode::Normal;
            return Vec::new();
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Esc => self.close_issues(),
            KeyCode::Enter => self.open_issue_spawn(),
            KeyCode::Up => picker.move_by(-1),
            KeyCode::Down => picker.move_by(1),
            KeyCode::Char('p') if ctrl => picker.move_by(-1),
            KeyCode::Char('n') if ctrl => picker.move_by(1),
            KeyCode::Backspace => picker.backspace(),
            KeyCode::Char(' ') => picker.toggle(),
            KeyCode::Char(c) if !ctrl && !alt => picker.type_char(c),
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn on_key_spawn(&mut self, key: KeyEvent) -> Vec<Action> {
        let len = self.profiles.len().max(1);
        let welcome = self.workspace_empty();
        let Some(form) = self.spawn.as_mut() else {
            self.mode = Mode::Normal;
            return Vec::new();
        };
        if std::mem::take(&mut form.prefixed) {
            if key.code != KeyCode::Char('I') {
                return Vec::new();
            }
            if !form.task.trim().is_empty() {
                self.set_flash("clear the task to pick issues");
                return Vec::new();
            }
            self.spawn = None;
            return self.open_issues();
        }
        // The welcome screen offers its issues while the form covers it.
        if welcome && form.issues.is_empty() && self.prefix.matches(&key) {
            form.prefixed = true;
            return Vec::new();
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Char('j') if ctrl => form.newline(),
            KeyCode::Char('n') if ctrl => return self.send_spawn(true),
            KeyCode::Char('u') if ctrl => form.clear_field(),
            KeyCode::Enter if alt || shift => form.newline(),
            KeyCode::Enter => return self.send_spawn(false),
            KeyCode::BackTab | KeyCode::Up => form.prev_field(),
            KeyCode::Tab if shift => form.prev_field(),
            KeyCode::Tab | KeyCode::Down => form.next_field(),
            KeyCode::Left => form.profile = (form.profile + len - 1) % len,
            KeyCode::Right => form.profile = (form.profile + 1) % len,
            KeyCode::Backspace => form.backspace(),
            KeyCode::Char(c) if !ctrl && !alt => {
                if c == ' ' && form.field == Field::Worktree {
                    form.worktree = !form.worktree;
                } else {
                    form.type_char(c);
                }
            }
            KeyCode::Esc => {
                self.spawn = None;
                self.mode = Mode::Normal;
            }
            _ => {}
        }
        Vec::new()
    }

    /// Starts the agent of the form, closing it unless `keep_open`, which
    /// leaves it ready for another task.
    fn send_spawn(&mut self, keep_open: bool) -> Vec<Action> {
        let Some(mut form) = self.spawn.take() else {
            return Vec::new();
        };
        let Some(req) = self.spawn_request(&form) else {
            self.mode = Mode::Normal;
            return Vec::new();
        };
        if !form.issues.is_empty() {
            // Not kept in `sent_spawns`: errors don't say which request they
            // answer, and reopening the wrong issue would start it twice.
            self.mode = Mode::Normal;
            return form
                .issues
                .iter()
                .map(|&issue| {
                    Action::Send(ClientMsg::Spawn(SpawnRequest {
                        issue: Some(issue),
                        ..req.clone()
                    }))
                })
                .collect();
        }
        self.spawn_worktree = form.worktree;
        self.sent_spawns.push_back(form.clone());
        if let Some(split) = form.split.take() {
            self.pending_split = Some(split);
        }
        if keep_open {
            form.task.clear();
            form.name = None;
            form.field = Field::Task;
            self.spawn = Some(form);
        } else {
            self.mode = Mode::Normal;
        }
        vec![Action::Send(ClientMsg::Spawn(req))]
    }
}
