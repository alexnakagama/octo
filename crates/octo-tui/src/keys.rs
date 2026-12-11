//! Encodes key presses as the bytes a terminal would send to a program.

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use vt100::{MouseProtocolEncoding, MouseProtocolMode};

/// xterm modifier parameter: 1 + shift(1) + alt(2) + ctrl(4).
fn modifier_param(m: KeyModifiers) -> u8 {
    1 + u8::from(m.contains(KeyModifiers::SHIFT))
        + 2 * u8::from(m.contains(KeyModifiers::ALT))
        + 4 * u8::from(m.contains(KeyModifiers::CONTROL))
}

fn has_mods(m: KeyModifiers) -> bool {
    m.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT | KeyModifiers::CONTROL)
}

fn ctrl_byte(c: char) -> Option<u8> {
    match c.to_ascii_lowercase() {
        c @ 'a'..='z' => Some(c as u8 - b'a' + 1),
        ' ' | '@' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

/// Cursor-style key: `ESC [ X`, `ESC O X` in application mode, or
/// `ESC [ 1 ; m X` with modifiers.
fn cursor_key(letter: char, mods: KeyModifiers, app_cursor: bool) -> Vec<u8> {
    if has_mods(mods) {
        format!("\x1b[1;{}{letter}", modifier_param(mods)).into_bytes()
    } else if app_cursor {
        format!("\x1bO{letter}").into_bytes()
    } else {
        format!("\x1b[{letter}").into_bytes()
    }
}

/// `ESC [ n ~`, or `ESC [ n ; m ~` with modifiers.
fn tilde_key(n: u8, mods: KeyModifiers) -> Vec<u8> {
    if has_mods(mods) {
        format!("\x1b[{n};{}~", modifier_param(mods)).into_bytes()
    } else {
        format!("\x1b[{n}~").into_bytes()
    }
}

/// Bytes for `key`, or `None` if it has no terminal encoding.
/// `app_cursor` is the pane's application-cursor mode (DECCKM).
pub fn encode(key: KeyEvent, app_cursor: bool) -> Option<Vec<u8>> {
    let mods = key.modifiers;
    let alt = mods.contains(KeyModifiers::ALT);
    let with_alt = |mut bytes: Vec<u8>| {
        if alt {
            bytes.insert(0, 0x1b);
        }
        bytes
    };
    let bytes = match key.code {
        KeyCode::Char(c) if mods.contains(KeyModifiers::CONTROL) => with_alt(vec![ctrl_byte(c)?]),
        KeyCode::Char(c) => with_alt(c.to_string().into_bytes()),
        KeyCode::Enter if mods.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT) => {
            b"\x1b\r".to_vec()
        }
        KeyCode::Enter => b"\r".to_vec(),
        KeyCode::Tab => with_alt(b"\t".to_vec()),
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Backspace if mods.contains(KeyModifiers::CONTROL) => with_alt(vec![0x08]),
        KeyCode::Backspace => with_alt(vec![0x7f]),
        KeyCode::Esc => with_alt(vec![0x1b]),
        KeyCode::Up => cursor_key('A', mods, app_cursor),
        KeyCode::Down => cursor_key('B', mods, app_cursor),
        KeyCode::Right => cursor_key('C', mods, app_cursor),
        KeyCode::Left => cursor_key('D', mods, app_cursor),
        KeyCode::Home => cursor_key('H', mods, app_cursor),
        KeyCode::End => cursor_key('F', mods, app_cursor),
        KeyCode::Insert => tilde_key(2, mods),
        KeyCode::Delete => tilde_key(3, mods),
        KeyCode::PageUp => tilde_key(5, mods),
        KeyCode::PageDown => tilde_key(6, mods),
        KeyCode::F(n @ 1..=4) => {
            let letter = (b'P' + n - 1) as char;
            if has_mods(mods) {
                format!("\x1b[1;{}{letter}", modifier_param(mods)).into_bytes()
            } else {
                format!("\x1bO{letter}").into_bytes()
            }
        }
        KeyCode::F(n @ 5..=12) => {
            const CODES: [u8; 8] = [15, 17, 18, 19, 20, 21, 23, 24];
            tilde_key(CODES[usize::from(n - 5)], mods)
        }
        _ => return None,
    };
    Some(bytes)
}

/// Bytes for a mouse event at (`col`, `row`), zero-based inside the pane's
/// terminal area, as the pane's program asked to receive it. `None` if the mode
/// doesn't report this kind of event, or the position doesn't fit the encoding.
pub fn encode_mouse(
    ev: &MouseEvent,
    col: u16,
    row: u16,
    mode: MouseProtocolMode,
    enc: MouseProtocolEncoding,
) -> Option<Vec<u8>> {
    let button = |b: MouseButton| match b {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    };
    let reports = |release: bool, motion: bool| match mode {
        MouseProtocolMode::None => false,
        MouseProtocolMode::Press => !release && !motion,
        MouseProtocolMode::PressRelease => !motion,
        MouseProtocolMode::ButtonMotion | MouseProtocolMode::AnyMotion => true,
    };
    // (button code, is a release)
    let (code, release) = match ev.kind {
        MouseEventKind::Down(b) if reports(false, false) => (button(b), false),
        MouseEventKind::Up(b) if reports(true, false) => (button(b), true),
        MouseEventKind::Drag(b) if reports(false, true) => (button(b) + 32, false),
        MouseEventKind::Moved if mode == MouseProtocolMode::AnyMotion => (3 + 32, false),
        MouseEventKind::ScrollUp if reports(false, false) => (64, false),
        MouseEventKind::ScrollDown if reports(false, false) => (65, false),
        MouseEventKind::ScrollLeft if reports(false, false) => (66, false),
        MouseEventKind::ScrollRight if reports(false, false) => (67, false),
        _ => return None,
    };
    let mods = ev.modifiers;
    let code = code
        + 4 * u8::from(mods.contains(KeyModifiers::SHIFT))
        + 8 * u8::from(mods.contains(KeyModifiers::ALT))
        + 16 * u8::from(mods.contains(KeyModifiers::CONTROL));
    let (x, y) = (u32::from(col) + 1, u32::from(row) + 1);
    match enc {
        MouseProtocolEncoding::Sgr => {
            let end = if release { 'm' } else { 'M' };
            Some(format!("\x1b[<{code};{x};{y}{end}").into_bytes())
        }
        MouseProtocolEncoding::Default | MouseProtocolEncoding::Utf8 => {
            // Releases carry no button here.
            let code = if release { (code & !3) | 3 } else { code };
            let mut out = b"\x1b[M".to_vec();
            let mut push = |v: u32| -> Option<()> {
                let v = v + 32;
                if enc == MouseProtocolEncoding::Utf8 {
                    let mut buf = [0; 4];
                    out.extend_from_slice(char::from_u32(v)?.encode_utf8(&mut buf).as_bytes());
                } else {
                    out.push(u8::try_from(v).ok()?);
                }
                Some(())
            };
            push(u32::from(code))?;
            push(x)?;
            push(y)?;
            Some(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    fn enc(code: KeyCode, mods: KeyModifiers) -> Vec<u8> {
        encode(key(code, mods), false).unwrap()
    }

    #[test]
    fn plain_and_control_chars() {
        assert_eq!(enc(KeyCode::Char('é'), KeyModifiers::NONE), "é".as_bytes());
        assert_eq!(enc(KeyCode::Char('c'), KeyModifiers::CONTROL), [3]);
        assert_eq!(enc(KeyCode::Char(' '), KeyModifiers::CONTROL), [0]);
        assert_eq!(enc(KeyCode::Char('x'), KeyModifiers::ALT), b"\x1bx");
    }

    #[test]
    fn special_keys() {
        assert_eq!(enc(KeyCode::Enter, KeyModifiers::NONE), b"\r");
        assert_eq!(enc(KeyCode::Enter, KeyModifiers::SHIFT), b"\x1b\r");
        assert_eq!(enc(KeyCode::Backspace, KeyModifiers::NONE), [0x7f]);
        assert_eq!(enc(KeyCode::BackTab, KeyModifiers::SHIFT), b"\x1b[Z");
        assert_eq!(enc(KeyCode::Delete, KeyModifiers::NONE), b"\x1b[3~");
        assert_eq!(enc(KeyCode::F(5), KeyModifiers::NONE), b"\x1b[15~");
        assert_eq!(enc(KeyCode::F(1), KeyModifiers::NONE), b"\x1bOP");
    }

    #[test]
    fn arrows_respect_mode_and_modifiers() {
        assert_eq!(enc(KeyCode::Up, KeyModifiers::NONE), b"\x1b[A");
        assert_eq!(
            encode(key(KeyCode::Up, KeyModifiers::NONE), true).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(enc(KeyCode::Left, KeyModifiers::CONTROL), b"\x1b[1;5D");
    }

    fn mouse(kind: MouseEventKind, mods: KeyModifiers) -> MouseEvent {
        MouseEvent {
            kind,
            column: 0,
            row: 0,
            modifiers: mods,
        }
    }

    fn encode_mouse_with(
        kind: MouseEventKind,
        mode: MouseProtocolMode,
        enc: MouseProtocolEncoding,
    ) -> Option<Vec<u8>> {
        encode_mouse(&mouse(kind, KeyModifiers::NONE), 4, 9, mode, enc)
    }

    #[test]
    fn encode_mouse_sgr_press_and_release() {
        use MouseProtocolEncoding::Sgr;
        use MouseProtocolMode::PressRelease;
        let down = MouseEventKind::Down(MouseButton::Left);
        let up = MouseEventKind::Up(MouseButton::Left);
        assert_eq!(
            encode_mouse_with(down, PressRelease, Sgr).unwrap(),
            b"\x1b[<0;5;10M"
        );
        assert_eq!(
            encode_mouse_with(up, PressRelease, Sgr).unwrap(),
            b"\x1b[<0;5;10m"
        );
        assert_eq!(
            encode_mouse_with(MouseEventKind::ScrollUp, PressRelease, Sgr).unwrap(),
            b"\x1b[<64;5;10M"
        );
    }

    #[test]
    fn encode_mouse_respects_the_mode() {
        use MouseProtocolEncoding::Sgr;
        use MouseProtocolMode::*;
        let down = MouseEventKind::Down(MouseButton::Right);
        let up = MouseEventKind::Up(MouseButton::Right);
        let drag = MouseEventKind::Drag(MouseButton::Left);
        assert_eq!(encode_mouse_with(down, None, Sgr), Option::None);
        assert!(encode_mouse_with(down, Press, Sgr).is_some());
        assert_eq!(encode_mouse_with(up, Press, Sgr), Option::None);
        assert_eq!(encode_mouse_with(drag, PressRelease, Sgr), Option::None);
        assert_eq!(
            encode_mouse_with(drag, ButtonMotion, Sgr).unwrap(),
            b"\x1b[<32;5;10M"
        );
        assert_eq!(
            encode_mouse_with(MouseEventKind::Moved, ButtonMotion, Sgr),
            Option::None
        );
        assert_eq!(
            encode_mouse_with(MouseEventKind::Moved, AnyMotion, Sgr).unwrap(),
            b"\x1b[<35;5;10M"
        );
    }

    #[test]
    fn encode_mouse_modifiers_and_default_encoding() {
        use MouseProtocolEncoding::{Default, Sgr};
        use MouseProtocolMode::PressRelease;
        let mods = KeyModifiers::SHIFT | KeyModifiers::CONTROL;
        let ev = mouse(MouseEventKind::Down(MouseButton::Middle), mods);
        assert_eq!(
            encode_mouse(&ev, 0, 0, PressRelease, Sgr).unwrap(),
            b"\x1b[<21;1;1M"
        );
        let down = MouseEventKind::Down(MouseButton::Left);
        assert_eq!(
            encode_mouse_with(down, PressRelease, Default).unwrap(),
            [0x1b, b'[', b'M', 32, 32 + 5, 32 + 10]
        );
        let up = MouseEventKind::Up(MouseButton::Left);
        assert_eq!(
            encode_mouse_with(up, PressRelease, Default).unwrap(),
            [0x1b, b'[', b'M', 35, 32 + 5, 32 + 10]
        );
        // Column 223 (1-based 224) doesn't fit in a byte.
        let ev = mouse(down, KeyModifiers::NONE);
        assert!(encode_mouse(&ev, 222, 0, PressRelease, Default).is_some());
        assert_eq!(
            encode_mouse(&ev, 223, 0, PressRelease, Default),
            Option::None
        );
    }
}
