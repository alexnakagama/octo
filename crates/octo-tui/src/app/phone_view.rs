//! The phone view dialog and its paired devices.

use octo_protocol::ClientMsg;
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::App;
use super::modes::{Action, Mode};

impl App {
    pub(super) fn web_on(&self) -> bool {
        self.web.as_ref().is_some_and(|w| w.enabled)
    }

    pub(super) fn pair_msg(&self) -> Action {
        Action::Send(ClientMsg::WebPair {
            reply: self.pair_reply,
        })
    }

    fn close_phone_view(&mut self) -> Vec<Action> {
        self.mode = Mode::Normal;
        vec![Action::Send(ClientMsg::WebCancelPair)]
    }

    pub(super) fn on_key_phone_view(&mut self, key: KeyEvent) -> Vec<Action> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return self.close_phone_view(),
            KeyCode::Char('t') => {
                if self.web_on() {
                    return vec![Action::Send(ClientMsg::SetWeb { enabled: false })];
                }
                return vec![
                    Action::Send(ClientMsg::SetWeb { enabled: true }),
                    self.pair_msg(),
                ];
            }
            KeyCode::Char('n') if self.web_on() => return vec![self.pair_msg()],
            KeyCode::Char('r') if self.web_on() && self.web.as_ref().is_some_and(|w| w.reply) => {
                self.pair_reply = !self.pair_reply;
                return vec![self.pair_msg()];
            }
            KeyCode::Char('d') => self.mode = Mode::PhoneDevices { selected: 0 },
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn on_key_phone_devices(&mut self, key: KeyEvent, selected: usize) -> Vec<Action> {
        let devices = self.web.as_ref().map_or(&[][..], |w| &w.devices[..]);
        let last = devices.len().saturating_sub(1);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::PhoneView,
            KeyCode::Down | KeyCode::Char('j') => {
                self.mode = Mode::PhoneDevices {
                    selected: selected.saturating_add(1).min(last),
                };
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.mode = Mode::PhoneDevices {
                    selected: selected.saturating_sub(1),
                };
            }
            KeyCode::Char('x') => {
                if let Some(d) = devices.get(selected) {
                    let id = Some(d.id.clone());
                    self.mode = Mode::PhoneDevices {
                        selected: selected.min(last.saturating_sub(1)),
                    };
                    return vec![Action::Send(ClientMsg::WebRevoke { id })];
                }
            }
            KeyCode::Char('X') => {
                self.mode = Mode::PhoneDevices { selected: 0 };
                return vec![Action::Send(ClientMsg::WebRevoke { id: None })];
            }
            _ => {}
        }
        Vec::new()
    }
}
