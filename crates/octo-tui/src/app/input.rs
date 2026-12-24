//! Keys, pastes and commands.

use octo_protocol::ClientMsg;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::App;
use super::modes::{Action, Mode, NavRow, Pending, PromptFor, ReplyKind};
use super::sidebar::SidebarOrder;
use crate::commands::Command;
use crate::split::{Dir, Side};
use crate::{keys, view};

impl App {
    pub fn on_paste(&mut self, text: String) -> Vec<Action> {
        if self.offline.is_some() {
            return Vec::new();
        }
        self.selection = None;
        if let Some(form) = self.spawn.as_mut() {
            form.paste(&text);
            return Vec::new();
        }
        if self.mode == Mode::Issues
            && let Some(picker) = self.issues.as_mut()
        {
            text.chars()
                .filter(|c| !c.is_control())
                .for_each(|c| picker.type_char(c));
            return Vec::new();
        }
        let replying = self.reply.as_ref().map(|r| r.kind);
        let palette = matches!(self.mode, Mode::Palette { .. });
        let typing = matches!(replying, Some(ReplyKind::Text | ReplyKind::Queue));
        if palette || matches!(self.mode, Mode::Prompt(_)) || typing {
            // The box is one line, and pasting must not submit it.
            let text = text.replace("\r\n", "\n").replace(['\r', '\n'], " ");
            self.input.extend(text.chars().filter(|c| !c.is_control()));
            if palette {
                self.palette_select_first();
            }
            return Vec::new();
        }
        if let Some(search) = self.search.as_mut().filter(|s| s.typing) {
            // As above: one line, and it doesn't end the typing.
            let text = text.replace("\r\n", "\n").replace(['\r', '\n'], " ");
            search.text.extend(text.chars().filter(|c| !c.is_control()));
            self.search_again();
            return Vec::new();
        }
        if self.mode != Mode::Normal {
            return Vec::new();
        }
        let Some(entry) = self.focused_entry() else {
            return Vec::new();
        };
        let data = if entry.mirror.screen().bracketed_paste() {
            format!("\x1b[200~{text}\x1b[201~").into_bytes()
        } else {
            text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
        };
        vec![Action::Send(ClientMsg::Input {
            pane: entry.info.id,
            data,
        })]
    }

    /// Keys are dropped, not queued: replaying old ones into an agent is
    /// dangerous.
    fn on_key_offline(&mut self, key: KeyEvent) -> Vec<Action> {
        let after_prefix = std::mem::replace(&mut self.offline_prefix, self.prefix.matches(&key));
        if after_prefix && key.code == KeyCode::Char('d') {
            return vec![Action::Detach];
        }
        Vec::new()
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Action> {
        if self.offline.is_some() {
            return self.on_key_offline(key);
        }
        // Any key cancels a selection; Esc does only that.
        if self.selection.take().is_some() && key.code == KeyCode::Esc {
            return Vec::new();
        }
        match self.mode {
            Mode::Normal => self.on_key_normal(key),
            Mode::Prefix => {
                self.mode = Mode::Normal;
                self.on_key_prefix(key)
            }
            Mode::Spawn => self.on_key_spawn(key),
            Mode::Issues => self.on_key_issues(key),
            Mode::SplitPick { dir, selected } => self.on_key_split_pick(key, dir, selected),
            Mode::Scroll => self.on_key_scroll(key),
            Mode::Diff => self.on_key_diff(key),
            Mode::Confirm(pending) => self.on_key_confirm(key, pending),
            Mode::Overview { .. } if self.reply.is_some() => self.on_key_reply(key),
            Mode::Overview { selected } => self.on_key_overview(key, selected),
            Mode::Board { selected } => self.on_key_board(key, selected),
            Mode::Files { selected } => self.on_key_files(key, selected),
            Mode::Away { selected } => self.on_key_away(key, selected),
            Mode::Navigator { selected } => self.on_key_navigator(key, selected),
            Mode::Prompt(what) => self.on_key_prompt(key, what),
            Mode::Menu { on, selected } => self.on_key_menu(key, on, selected),
            Mode::ThemePick { selected } => self.on_key_theme_pick(key, selected),
            Mode::PrPreview => self.on_key_pr_preview(key),
            Mode::CatchUp => self.on_key_catch_up(key),
            Mode::PhoneView => self.on_key_phone_view(key),
            Mode::PhoneDevices { selected } => self.on_key_phone_devices(key, selected),
            Mode::Help { scroll } => self.on_key_help(key, scroll),
            Mode::Palette { selected } => self.on_key_palette(key, selected),
        }
    }

    fn on_key_confirm(&mut self, key: KeyEvent, pending: Pending) -> Vec<Action> {
        self.leave_review();
        if key.code != KeyCode::Char('y') {
            return Vec::new();
        }
        let msg = match pending {
            Pending::Resolve(pane) => return self.send_conflicts(pane).into_iter().collect(),
            Pending::Update(pane) => ClientMsg::Update { pane },
            Pending::Merge(pane) => ClientMsg::Merge { pane },
            Pending::Discard(pane) => ClientMsg::Discard { pane },
            Pending::CleanUpPr(pane) => ClientMsg::CleanUpPr { pane },
            Pending::ClosePane(pane) => ClientMsg::Close { pane },
            Pending::CloseWorkspace(workspace) => ClientMsg::CloseWorkspace { workspace },
            Pending::Quit => ClientMsg::Shutdown,
        };
        vec![Action::Send(msg)]
    }

    fn on_key_normal(&mut self, key: KeyEvent) -> Vec<Action> {
        if self.prefix.matches(&key) {
            self.mode = Mode::Prefix;
            return Vec::new();
        }
        // Ctrl-Up/Down switch agents without the prefix, so agents never see them.
        if key.modifiers == KeyModifiers::CONTROL {
            match key.code {
                KeyCode::Up => {
                    self.focus_offset(-1);
                    return Vec::new();
                }
                KeyCode::Down => {
                    self.focus_offset(1);
                    return Vec::new();
                }
                _ => {}
            }
        }
        if key.code == KeyCode::Enter && key.modifiers.is_empty() && self.workspace_empty() {
            self.open_spawn(0, None);
            return Vec::new();
        }
        let Some(entry) = self.focused_entry() else {
            return Vec::new();
        };
        if entry.info.state.is_exited() {
            let pane = entry.info.id;
            let fresh = match key.code {
                KeyCode::Char('r') if key.modifiers.is_empty() => Some(false),
                KeyCode::Char('R') if (key.modifiers - KeyModifiers::SHIFT).is_empty() => {
                    Some(true)
                }
                _ => None,
            };
            if let Some(fresh) = fresh
                && view::shows_exit_card(self, pane)
            {
                return vec![Action::Send(ClientMsg::Restart { pane, fresh })];
            }
            self.set_flash(format!(
                "this agent has exited: {} x closes it",
                self.prefix
            ));
            return Vec::new();
        }
        let app_cursor = entry.mirror.screen().application_cursor();
        let pane = entry.info.id;
        keys::encode(key, app_cursor)
            .map(|data| vec![Action::Send(ClientMsg::Input { pane, data })])
            .unwrap_or_default()
    }

    fn on_key_prefix(&mut self, key: KeyEvent) -> Vec<Action> {
        if self.prefix.matches(&key) {
            // Prefix twice sends the prefix key itself.
            return self
                .focused
                .zip(keys::encode(self.prefix.key(), false))
                .map(|(pane, data)| vec![Action::Send(ClientMsg::Input { pane, data })])
                .unwrap_or_default();
        }
        match key.code {
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down
                if self.split_count() > 1 =>
            {
                let side = match key.code {
                    KeyCode::Left => Side::Left,
                    KeyCode::Right => Side::Right,
                    KeyCode::Up => Side::Up,
                    _ => Side::Down,
                };
                if key.modifiers.contains(KeyModifiers::SHIFT) {
                    self.resize_focused(side);
                } else {
                    self.focus_side(side);
                }
            }
            KeyCode::Right | KeyCode::Down => self.focus_offset(1),
            KeyCode::Left | KeyCode::Up => self.focus_offset(-1),
            KeyCode::Char(d @ '1'..='9') => {
                let idx = usize::from(d as u8 - b'1');
                if let Some(id) = self.workspaces.get(idx).map(|w| w.id) {
                    self.switch_workspace(id);
                }
            }
            KeyCode::Char(':') => self.open_palette(),
            KeyCode::Char(c) => {
                if let Some(command) = Command::from_key(c) {
                    return self.run_command(command);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn run_command(&mut self, command: Command) -> Vec<Action> {
        match command {
            Command::Spawn => self.open_spawn(0, None),
            Command::Issues => return self.open_issues(),
            Command::SplitRight => self.open_split_pick(Dir::Right),
            Command::SplitDown => self.open_split_pick(Dir::Down),
            Command::Unsplit => self.unsplit(),
            Command::Next => self.focus_offset(1),
            Command::Prev => self.focus_offset(-1),
            Command::NewWorkspace => {
                self.awaiting_workspace = true;
                return vec![Action::Send(ClientMsg::CreateWorkspace {
                    name: None,
                    cwd: None,
                })];
            }
            Command::Restart => {
                if let Some(entry) = self.focused_entry() {
                    let pane = entry.info.id;
                    if entry.info.state.is_exited() {
                        return vec![Action::Send(ClientMsg::Restart { pane, fresh: false })];
                    }
                    self.set_flash("only an exited agent can restart");
                }
            }
            Command::SortSidebar => {
                self.sidebar_order = match self.sidebar_order {
                    SidebarOrder::Created => SidebarOrder::Attention,
                    SidebarOrder::Attention => SidebarOrder::Created,
                };
            }
            Command::Pin => {
                if let Some(pane) = self.focused {
                    return self.toggle_pin(pane);
                }
            }
            Command::Rename => {
                if let Some(pane) = self.focused {
                    self.prompt_rename_pane(pane);
                }
            }
            Command::RenameWorkspace => {
                self.input.clear();
                self.mode = Mode::Prompt(PromptFor::Rename(self.current));
            }
            Command::CloseWorkspace => {
                if self.workspaces.len() < 2 {
                    self.set_flash("can't close the last workspace");
                } else {
                    self.mode = Mode::Confirm(Pending::CloseWorkspace(self.current));
                }
            }
            Command::PrevWorkspace => self.workspace_offset(-1),
            Command::NextWorkspace => self.workspace_offset(1),
            Command::OldestWaiting => self.focus_next_waiting(),
            Command::QueuePrompt => {
                if let Some(pane) = self.focused {
                    self.open_queue(pane);
                }
            }
            Command::ClearQueue => {
                if let Some(entry) = self.focused_entry() {
                    let pane = entry.info.id;
                    if entry.info.queued.is_empty() {
                        self.set_flash("nothing is queued");
                    } else {
                        return vec![Action::Send(ClientMsg::ClearQueue { pane })];
                    }
                }
            }
            Command::Overview => {
                let selected = self
                    .focused
                    .and_then(|f| self.overview_order().iter().position(|&id| id == f))
                    .unwrap_or(0);
                self.mode = Mode::Overview { selected };
            }
            Command::Board => {
                self.mode = Mode::Board {
                    selected: self.focused,
                };
            }
            Command::Files => self.mode = Mode::Files { selected: 0 },
            Command::CatchUp => {
                if let Some(pane) = self.focused {
                    return vec![Action::Send(ClientMsg::CatchUp { pane })];
                }
            }
            Command::Away => {
                if self.away_rows().is_empty() {
                    self.set_flash("nothing new");
                } else {
                    self.mode = Mode::Away { selected: 0 };
                }
            }
            Command::GoTo => {
                self.mode = Mode::Navigator {
                    selected: self
                        .focused
                        .map_or(NavRow::Workspace(self.current), NavRow::Pane),
                };
            }
            Command::Sidebar => self.wide_sidebar = !self.wide_sidebar,
            Command::Theme => return self.open_theme_pick(),
            Command::PhoneView => {
                self.mode = Mode::PhoneView;
                if self.web_on() {
                    return vec![self.pair_msg()];
                }
            }
            Command::Help => self.mode = Mode::Help { scroll: 0 },
            Command::Zoom => self.zoomed = !self.zoomed,
            Command::Scroll => {
                if self.focused.is_some() {
                    self.mode = Mode::Scroll;
                    return if self.mouse {
                        Vec::new()
                    } else {
                        vec![Action::SetMouseCapture(true)]
                    };
                }
            }
            Command::Close => {
                if let Some(pane) = self.focused {
                    return vec![Action::Send(ClientMsg::Close { pane })];
                }
            }
            Command::Diff => {
                if let Some(pane) = self.focused_worktree() {
                    return vec![Action::Send(ClientMsg::Diff { pane })];
                }
            }
            Command::Merge => {
                if let Some(pane) = self.focused_worktree() {
                    self.mode = Mode::Confirm(Pending::Merge(pane));
                }
            }
            Command::Update => {
                if let Some(pane) = self.focused_worktree() {
                    let conflicts = self
                        .focused_entry()
                        .and_then(|e| e.info.base.as_ref())
                        .map(|b| b.conflicts.clone())
                        .unwrap_or_default();
                    if conflicts.is_empty() {
                        return vec![Action::Send(ClientMsg::Update { pane })];
                    }
                    self.offer(Pending::Resolve(pane), pane, &conflicts, "update");
                }
            }
            Command::PullRequest => {
                if let Some(pane) = self.focused_worktree()
                    && let Some(entry) = self.focused_entry()
                {
                    if entry.info.pr.is_some() {
                        return vec![self.open_pr(pane, None)];
                    }
                    self.input = entry.info.name.clone();
                    self.mode = Mode::Prompt(PromptFor::PullRequest(pane));
                }
            }
            Command::FollowUp => return self.follow_up_pr(),
            Command::Discard => {
                if let Some(pane) = self.focused_worktree() {
                    self.mode = Mode::Confirm(Pending::Discard(pane));
                }
            }
            Command::Quit => self.mode = Mode::Confirm(Pending::Quit),
            Command::Detach => return vec![Action::Detach],
        }
        Vec::new()
    }
}
