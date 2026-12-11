//! Terminal notifications: how we tell the user a pane is waiting for them.

use std::str::FromStr;

/// Which escape sequences the terminal gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotifyStyle {
    Off,
    /// Only the terminal bell.
    Bell,
    /// Bell plus an OSC 9 desktop notification (iTerm2, Windows Terminal).
    Osc9,
    /// Bell plus an OSC 777 desktop notification (VTE, foot, Ghostty, WezTerm).
    #[default]
    Osc777,
}

impl FromStr for NotifyStyle {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "off" => Ok(Self::Off),
            "bell" => Ok(Self::Bell),
            "osc9" => Ok(Self::Osc9),
            "osc777" => Ok(Self::Osc777),
            _ => Err(format!(
                "unknown notify style `{s}` (expected off, bell, osc9 or osc777)"
            )),
        }
    }
}

/// The bytes to write to the terminal for one notification.
pub fn encode(style: NotifyStyle, title: &str, body: &str) -> Vec<u8> {
    let (title, body) = (clean(title), clean(body));
    match style {
        NotifyStyle::Off => Vec::new(),
        NotifyStyle::Bell => b"\x07".to_vec(),
        NotifyStyle::Osc9 => format!("\x07\x1b]9;{body}\x1b\\").into_bytes(),
        NotifyStyle::Osc777 => format!("\x07\x1b]777;notify;{title};{body}\x1b\\").into_bytes(),
    }
}

/// Drops anything that could end or restructure the OSC sequence.
fn clean(s: &str) -> String {
    s.chars()
        .filter(|&c| c >= ' ' && c != '\x7f' && c != ';')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_styles_in_any_case() {
        assert_eq!("off".parse(), Ok(NotifyStyle::Off));
        assert_eq!("Bell".parse(), Ok(NotifyStyle::Bell));
        assert_eq!("OSC9".parse(), Ok(NotifyStyle::Osc9));
        assert_eq!("osc777".parse(), Ok(NotifyStyle::Osc777));
        assert!("nope".parse::<NotifyStyle>().is_err());
    }

    #[test]
    fn encodes_each_style() {
        assert!(encode(NotifyStyle::Off, "t", "b").is_empty());
        assert_eq!(encode(NotifyStyle::Bell, "t", "b"), b"\x07");
        assert_eq!(encode(NotifyStyle::Osc9, "t", "b"), b"\x07\x1b]9;b\x1b\\");
        assert_eq!(
            encode(NotifyStyle::Osc777, "t", "b"),
            b"\x07\x1b]777;notify;t;b\x1b\\"
        );
    }

    #[test]
    fn strips_characters_that_could_break_the_sequence() {
        assert_eq!(
            encode(NotifyStyle::Osc777, "a;b", "c\x1b\\\x07\x7f\nd"),
            b"\x07\x1b]777;notify;ab;c\\d\x1b\\"
        );
    }
}
