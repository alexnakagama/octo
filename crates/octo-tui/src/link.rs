//! Web links in a pane's text: finding the one under the pointer and opening
//! it on the machine the UI runs on.

use std::process::Stdio;

use tokio::process::Command;

use crate::clipboard::on_path;

/// The `http(s)` URL shown at (`col`, `row`) of the screen, if any. A URL that
/// the terminal wrapped is joined, as far as it is visible.
pub fn at(screen: &vt100::Screen, col: u16, row: u16) -> Option<String> {
    let (rows, cols) = screen.size();
    if row >= rows.get() || col >= cols.get() {
        return None;
    }
    let mut first = row;
    while first > 0 && screen.row_wrapped(first - 1) {
        first -= 1;
    }
    let mut text = String::new();
    // Where the clicked cell starts in `text`.
    let mut clicked = 0;
    for r in first..rows.get() {
        for c in 0..cols.get() {
            let cell = screen.cell(r, c);
            // The second half of a wide char belongs to the first.
            if cell.is_some_and(vt100::Cell::is_wide_continuation) {
                continue;
            }
            if (r, c) <= (row, col) {
                clicked = text.len();
            }
            match cell {
                Some(cell) if cell.has_contents() => text.push_str(cell.contents()),
                _ => text.push(' '),
            }
        }
        if r >= row && !screen.row_wrapped(r) {
            break;
        }
    }
    url_at(&text, clicked).map(str::to_owned)
}

/// The URL in `text` that covers the byte at `index`.
fn url_at(text: &str, index: usize) -> Option<&str> {
    let mut from = 0;
    while let Some(rest) = text.get(from..) {
        let start = from
            + [rest.find("https://"), rest.find("http://")]
                .into_iter()
                .flatten()
                .min()?;
        if start > index {
            return None;
        }
        let tail = &text[start..];
        let end = tail.find(|c| !in_url(c)).unwrap_or(tail.len());
        let url = trim_end(&tail[..end]);
        if index < start + url.len() {
            let host = url.split_once("://").map_or("", |(_, host)| host);
            return host
                .starts_with(|c: char| c.is_alphanumeric() || c == '[')
                .then_some(url);
        }
        from = start + end;
    }
    None
}

fn in_url(c: char) -> bool {
    c.is_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(c)
}

/// Drops what belongs to the sentence around the URL: final punctuation, and
/// closing brackets that were not opened inside it.
fn trim_end(mut url: &str) -> &str {
    while let Some(last) = url.chars().last() {
        let unopened = |open| url.matches(last).count() > url.matches(open).count();
        let drop = match last {
            ')' => unopened('('),
            ']' => unopened('['),
            _ => ".,;:!?'*".contains(last),
        };
        if !drop {
            break;
        }
        url = &url[..url.len() - last.len_utf8()];
    }
    url
}

/// Opens `url` in the browser. False if this machine has no way to, for
/// example in a session over SSH. Must be called within a tokio runtime.
pub fn open(url: &str) -> bool {
    let program = opener(
        cfg!(target_os = "macos"),
        |name| std::env::var_os(name).is_some_and(|v| !v.is_empty()),
        on_path,
    );
    let Some(program) = program else {
        return false;
    };
    // The output would land on top of the UI. In its own process group, a
    // browser started by this outlives the terminal.
    let child = Command::new(program)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    let Ok(mut child) = child else {
        return false;
    };
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    true
}

fn opener(
    macos: bool,
    env: impl Fn(&str) -> bool,
    exists: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    let program = if macos {
        "open"
    } else if env("WAYLAND_DISPLAY") || env("DISPLAY") {
        "xdg-open"
    } else {
        // Without a display, xdg-open would look for a text browser.
        return None;
    };
    exists(program).then_some(program)
}

#[cfg(test)]
mod tests {
    use octo_protocol::Size;

    use super::*;
    use crate::mirror::PaneMirror;

    fn find(text: &str, clicked: &str) -> Option<String> {
        url_at(text, text.find(clicked).unwrap()).map(str::to_owned)
    }

    #[test]
    fn finds_only_the_url_under_the_pointer() {
        let text = "see https://a.example/x and http://b.example:80/?q=1#f now";
        assert_eq!(find(text, "a.ex").as_deref(), Some("https://a.example/x"));
        let b = Some("http://b.example:80/?q=1#f");
        assert_eq!(find(text, "http://b").as_deref(), b);
        assert_eq!(find(text, "#f").as_deref(), b);
        for outside in ["see", " and", "now"] {
            assert_eq!(find(text, outside), None, "{outside}");
        }
        assert_eq!(find("https:// x", "https"), None);
        assert_eq!(find("file:///etc/passwd", "etc"), None);
    }

    #[test]
    fn leaves_out_the_punctuation_around_it() {
        let cases = [
            ("(https://a.example/x).", "https://a.example/x"),
            ("[l](https://a.example/x)", "https://a.example/x"),
            ("\"https://a.example/x\",", "https://a.example/x"),
            ("│https://a.example/x│", "https://a.example/x"),
            ("**https://a.example/x**", "https://a.example/x"),
            ("https://a.example/x_(y)", "https://a.example/x_(y)"),
        ];
        for (text, url) in cases {
            assert_eq!(find(text, "a.example").as_deref(), Some(url), "{text}");
        }
        assert_eq!(find("https://a.example/x). b", "). b"), None);
    }

    #[test]
    fn joins_wrapped_rows_only() {
        let size = Size { rows: 5, cols: 12 };
        let mut m = PaneMirror::new(size);
        m.apply(1, "日https://a.example/long/path\r\nnext".as_bytes());
        let url = Some("https://a.example/long/path");
        for (col, row) in [(2, 0), (0, 1), (4, 2)] {
            assert_eq!(at(m.screen(), col, row).as_deref(), url, "{col},{row}");
        }
        // Either half of the wide char, a blank cell, the next line, outside.
        for (col, row) in [(0, 0), (1, 0), (9, 2), (0, 3), (0, 5), (12, 0)] {
            assert_eq!(at(m.screen(), col, row), None, "{col},{row}");
        }
    }

    #[test]
    fn opener_needs_a_display_except_on_macos() {
        let all = |_: &str| true;
        let none = |_: &str| false;
        assert_eq!(opener(true, none, all), Some("open"));
        assert_eq!(opener(false, |n| n == "DISPLAY", all), Some("xdg-open"));
        assert_eq!(opener(false, none, all), None);
        assert_eq!(opener(false, all, none), None);
    }
}
