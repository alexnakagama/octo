//! The key that starts an octo command.

use std::fmt;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::keys;

/// The key that starts an octo command. The default is Ctrl-B, as in tmux.
/// Agent CLIs may bind it too (Claude Code uses it to background a task), so
/// it can be changed with `prefix` in the config file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefix {
    pub(super) code: KeyCode,
    pub(super) modifiers: KeyModifiers,
}

impl Default for Prefix {
    fn default() -> Self {
        Prefix {
            code: KeyCode::Char('b'),
            modifiers: KeyModifiers::CONTROL,
        }
    }
}

impl Prefix {
    /// Parses `C-Space` or `C-<char>`.
    pub fn parse(s: &str) -> Result<Prefix, String> {
        let invalid = || format!("invalid prefix `{s}`: expected `C-Space` or `C-<char>`");
        let name = s.strip_prefix("C-").ok_or_else(invalid)?;
        let c = if name == "Space" {
            ' '
        } else {
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => c.to_ascii_lowercase(),
                _ => return Err(invalid()),
            }
        };
        let prefix = Prefix {
            code: KeyCode::Char(c),
            ..Prefix::default()
        };
        match keys::encode(prefix.key(), false).as_deref() {
            None => Err(format!("invalid prefix `{s}`: terminals can't send it")),
            Some(b"\x1b" | b"\r" | b"\t") => Err(format!(
                "invalid prefix `{s}`: terminals can't tell it from Esc, Enter or Tab"
            )),
            Some(_) => Ok(prefix),
        }
    }

    /// The key press that sends this prefix to a program.
    pub(super) fn key(&self) -> KeyEvent {
        KeyEvent::new(self.code, self.modifiers)
    }

    /// Whether `key` is the prefix. Characters are compared by the byte they
    /// send, because terminals report some under another name (Ctrl-Space as
    /// Ctrl-@, Ctrl-\ as Ctrl-4).
    pub fn matches(&self, key: &KeyEvent) -> bool {
        matches!(key.code, KeyCode::Char(_))
            && key.modifiers.contains(self.modifiers)
            && keys::encode(KeyEvent::new(key.code, self.modifiers), false)
                == keys::encode(self.key(), false)
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            KeyCode::Char(' ') => f.write_str("Ctrl-Space"),
            KeyCode::Char(c) => write!(f, "Ctrl-{}", c.to_ascii_uppercase()),
            code => write!(f, "Ctrl-{code}"),
        }
    }
}
