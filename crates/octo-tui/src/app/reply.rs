//! Replying to an agent from the overview.

use octo_protocol::{ActivityKind, AgentState, ClientMsg, PaneId};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::App;
use super::entry::is_shell;
use super::modes::{Action, Mode, Reply, ReplyKind};

impl App {
    /// Opens a reply to pane `id`, or flashes why it can't have one.
    pub(super) fn open_reply(&mut self, id: PaneId) {
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == id) else {
            return;
        };
        let asking = info
            .activity
            .as_ref()
            .is_some_and(|a| a.kind == ActivityKind::Permission);
        let kind = if info.state == AgentState::Working {
            ReplyKind::Queue
        } else if asking {
            ReplyKind::Keys
        } else {
            ReplyKind::Text
        };
        let refusal = if is_shell(info) {
            Some("it is a shell")
        } else if info.state.is_exited() {
            Some("the agent has exited")
        } else if kind == ReplyKind::Keys && self.overview_cols == 0 {
            Some("the list doesn't show the prompt")
        } else {
            None
        };
        if let Some(why) = refusal {
            self.set_flash(format!("can't reply: {why}"));
            return;
        }
        self.start_reply(id, kind);
    }

    fn start_reply(&mut self, id: PaneId, kind: ReplyKind) {
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == id) else {
            return;
        };
        self.reply = Some(Reply {
            pane: id,
            kind,
            since: info.state_since,
            activity: info.activity.clone(),
        });
        self.input.clear();
    }

    /// Opens the box queueing a prompt for pane `id`, on its overview card.
    pub(super) fn open_queue(&mut self, id: PaneId) {
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == id) else {
            return;
        };
        let refusal = if is_shell(info) {
            Some("it is a shell")
        } else if info.state.is_exited() {
            Some("the agent has exited")
        } else {
            None
        };
        if let Some(why) = refusal {
            self.set_flash(format!("can't queue: {why}"));
            return;
        }
        let selected = self.overview_order().iter().position(|&p| p == id);
        self.mode = Mode::Overview {
            selected: selected.unwrap_or(0),
        };
        self.start_reply(id, ReplyKind::Queue);
    }

    pub(super) fn close_reply(&mut self) {
        self.reply = None;
        self.input.clear();
    }

    pub(super) fn on_key_reply(&mut self, key: KeyEvent) -> Vec<Action> {
        let Some(kind) = self.reply.as_ref().map(|r| r.kind) else {
            return Vec::new();
        };
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match (kind, key.code) {
            (_, KeyCode::Esc) => self.close_reply(),
            (ReplyKind::Text, KeyCode::Enter) => return self.send_reply_text(),
            (ReplyKind::Queue, KeyCode::Enter) => return self.send_reply_queue(),
            (ReplyKind::Text | ReplyKind::Queue, KeyCode::Backspace) => {
                self.input.pop();
            }
            (ReplyKind::Text | ReplyKind::Queue, KeyCode::Char(c)) if plain => self.input.push(c),
            (ReplyKind::Keys, KeyCode::Char(c @ ('1' | '2' | '3'))) if plain => {
                return self.send_reply_key(c as u8);
            }
            // Deny: Esc itself only cancels the reply.
            (ReplyKind::Keys, KeyCode::Char('d')) if plain => return self.send_reply_key(0x1b),
            _ => {}
        }
        Vec::new()
    }

    /// Pastes the typed reply and moves on. A refusal keeps the box and its
    /// text.
    fn send_reply_text(&mut self) -> Vec<Action> {
        if self.input.trim().is_empty() {
            return Vec::new();
        }
        let Some(reply) = self.reply.as_mut() else {
            return Vec::new();
        };
        let pane = reply.pane;
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == pane) else {
            return Vec::new();
        };
        // Activity alone may change: a notification can follow the end of a
        // turn.
        if info.state_since != reply.since {
            reply.since = info.state_since;
            reply.activity = info.activity.clone();
            let flash = format!("{} has moved on, check again", info.name);
            self.set_flash(flash);
            return Vec::new();
        }
        let text = self.input.clone();
        let Some(paste) = self.paste_to_agent(pane, &text, "reply") else {
            return Vec::new();
        };
        self.reply_sent(pane);
        vec![paste]
    }

    /// Hands the typed prompt to the daemon's queue. The state may have moved
    /// on since the box opened: the daemon decides when to deliver.
    fn send_reply_queue(&mut self) -> Vec<Action> {
        if self.input.trim().is_empty() {
            return Vec::new();
        }
        let Some(pane) = self.reply.as_ref().map(|r| r.pane) else {
            return Vec::new();
        };
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == pane) else {
            return Vec::new();
        };
        if info.state.is_exited() {
            self.set_flash("can't queue: the agent has exited");
            return Vec::new();
        }
        let flash = format!("queued for {}", info.name);
        let text = std::mem::take(&mut self.input);
        self.close_reply();
        self.set_flash(flash);
        vec![Action::Send(ClientMsg::Queue { pane, text })]
    }

    /// Answers a permission prompt with one key, unless what was on screen when
    /// the reply opened may be gone.
    fn send_reply_key(&mut self, key: u8) -> Vec<Action> {
        let Some(reply) = self.reply.as_ref() else {
            return Vec::new();
        };
        let pane = reply.pane;
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == pane) else {
            return Vec::new();
        };
        if info.state != AgentState::Waiting
            || info.state_since != reply.since
            || info.activity != reply.activity
        {
            let flash = format!("{} has moved on, check again", info.name);
            self.close_reply();
            self.set_flash(flash);
            return Vec::new();
        }
        if self.overview_cols == 0 {
            self.set_flash("can't reply: the list doesn't show the prompt");
            return Vec::new();
        }
        self.reply_sent(pane);
        vec![Action::Send(ClientMsg::Input {
            pane,
            data: vec![key],
        })]
    }

    fn reply_sent(&mut self, pane: PaneId) {
        self.close_reply();
        if let Some(next) = self.next_to_answer(pane) {
            self.overview_select(next);
        }
    }

    /// The waiting agent after `sent`, in the order [`Self::focus_next_waiting`]
    /// visits them.
    fn next_to_answer(&self, sent: PaneId) -> Option<PaneId> {
        let waiting = |id: &PaneId| {
            self.panes
                .iter()
                .any(|p| p.info.id == *id && p.info.state == AgentState::Waiting)
        };
        let list: Vec<PaneId> = self.waiting_by_age().into_iter().filter(waiting).collect();
        let next = list
            .iter()
            .position(|&id| id == sent)
            .map_or(0, |i| (i + 1) % list.len());
        list.get(next).copied().filter(|&id| id != sent)
    }
}
