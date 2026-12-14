//! The QR code the phone view's overlay shows.

use qrcode::{Color, EcLevel, QrCode};

/// Light modules left around the code, so a camera can find it.
const QUIET: usize = 2;

/// `url` as a QR code, two modules to a row: `▀`, `▄` and `█` are the dark
/// halves, so it must be drawn dark on light. `None` if it can't be encoded.
pub fn qr_lines(url: &str) -> Option<Vec<String>> {
    let code = QrCode::with_error_correction_level(url, EcLevel::L).ok()?;
    let modules = code.to_colors();
    let width = code.width();
    let side = width + 2 * QUIET;
    let dark = |x: usize, y: usize| {
        let inside = |v: usize| v.checked_sub(QUIET).filter(|&v| v < width);
        inside(x)
            .zip(inside(y))
            .is_some_and(|(x, y)| modules[y * width + x] == Color::Dark)
    };
    let row = |y: usize| {
        (0..side)
            .map(|x| match (dark(x, y), dark(x, y + 1)) {
                (false, false) => ' ',
                (true, false) => '▀',
                (false, true) => '▄',
                (true, true) => '█',
            })
            .collect()
    };
    Some((0..side).step_by(2).map(row).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_square_with_a_quiet_zone() {
        let url = "http://192.168.100.200:7878/?t=0123456789abcdef0123456789abcdef";
        let lines = qr_lines(url).expect("encodes");
        let side = lines[0].chars().count();
        assert_eq!(lines.len(), side.div_ceil(2));
        assert!(lines.iter().all(|l| l.chars().count() == side));
        // The first row is the quiet zone, the second starts the finder.
        assert_eq!(lines[0].trim(), "");
        assert!(lines[1].starts_with("  █▀▀▀▀▀█ "), "{}", lines[1]);
    }

    #[test]
    fn too_long_a_text_has_no_code() {
        assert_eq!(qr_lines(&"x".repeat(8000)), None);
    }
}
