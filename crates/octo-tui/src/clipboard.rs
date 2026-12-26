//! Puts copied text on the system clipboard.
//!
//! OSC 52 is always written, since it reaches the user's machine over SSH too.
//! Some terminals ignore it, so a native tool runs as well if there is one.

use std::io;
use std::process::Stdio;

use crossterm::clipboard::CopyToClipboard;
use crossterm::execute;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// Sends `text` to the clipboard. Neither way reports whether it arrived.
/// Must be called within a tokio runtime.
pub fn copy(text: String) -> io::Result<()> {
    execute!(
        io::stdout(),
        CopyToClipboard::to_clipboard_from(text.as_str())
    )?;
    let tool = tool(
        cfg!(target_os = "macos"),
        |name| std::env::var_os(name).is_some_and(|v| !v.is_empty()),
        on_path,
    );
    if let Some(argv) = tool {
        tokio::spawn(feed(argv, text));
    }
    Ok(())
}

/// The command line of the native clipboard tool to use, if any.
fn tool(
    macos: bool,
    env: impl Fn(&str) -> bool,
    exists: impl Fn(&str) -> bool,
) -> Option<&'static [&'static str]> {
    if macos {
        return exists("pbcopy").then_some(&["pbcopy"]);
    }
    if env("WAYLAND_DISPLAY") && exists("wl-copy") {
        return Some(&["wl-copy"]);
    }
    if !env("DISPLAY") {
        return None;
    }
    if exists("xclip") {
        Some(&["xclip", "-selection", "clipboard"])
    } else if exists("xsel") {
        Some(&["xsel", "--clipboard", "--input"])
    } else {
        None
    }
}

pub fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// Runs the tool with `text` on its stdin. Errors are ignored: OSC 52 has
/// already been written, and there is nothing better to do.
async fn feed(argv: &'static [&'static str], text: String) {
    let Some((program, args)) = argv.split_first() else {
        return;
    };
    // The output would land on top of the UI.
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes()).await;
        // Dropped here, so the tool sees the end of its input.
    }
    let _ = child.wait().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(macos: bool, env: &[&str], installed: &[&str]) -> Option<&'static str> {
        tool(
            macos,
            |name| env.contains(&name),
            |name| installed.contains(&name),
        )
        .and_then(|argv| argv.first().copied())
    }

    const ALL: &[&str] = &["pbcopy", "wl-copy", "xclip", "xsel"];

    #[test]
    fn macos_uses_pbcopy() {
        assert_eq!(pick(true, &["DISPLAY"], ALL), Some("pbcopy"));
        assert_eq!(pick(true, &[], &[]), None);
    }

    #[test]
    fn wayland_prefers_wl_copy() {
        let env = ["WAYLAND_DISPLAY", "DISPLAY"];
        assert_eq!(pick(false, &env, ALL), Some("wl-copy"));
        // XWayland still works without wl-clipboard installed.
        assert_eq!(pick(false, &env, &["xclip"]), Some("xclip"));
    }

    #[test]
    fn x11_uses_xclip_then_xsel() {
        assert_eq!(pick(false, &["DISPLAY"], ALL), Some("xclip"));
        assert_eq!(pick(false, &["DISPLAY"], &["xsel"]), Some("xsel"));
        assert_eq!(pick(false, &["DISPLAY"], &["wl-copy"]), None);
    }

    #[test]
    fn no_display_means_no_tool() {
        assert_eq!(pick(false, &[], ALL), None);
    }
}
