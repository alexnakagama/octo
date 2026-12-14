//! Finds Codex's approval dialog on a pane's visible screen (ADR 0048). Codex
//! words its dialogs as below; a reworded one is simply not found.

/// Title lines of the approval dialogs.
const TITLES: [&str; 5] = [
    "Would you like to run the following command?",
    "Would you like to make the following edits?",
    "Would you like to grant these permissions?",
    "Would you like to send input to the existing terminal?",
    "Do you want to approve network access to",
];

/// Rows a title may be wrapped over in a narrow pane.
const TITLE_ROWS: usize = 3;

/// If `screen` shows an approval dialog, one line saying what it asks: the
/// command, the file to be edited, or else the dialog's title.
pub fn codex_approval(screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().map(str::trim).collect();
    let (at, title) = (0..lines.len()).rev().find_map(|at| {
        let rows = &lines[at..lines.len().min(at + TITLE_ROWS)];
        // The title must start on this row, not on a later one.
        let joined = rows.join(" ");
        let title = TITLES
            .iter()
            .find(|t| !lines[at].is_empty() && joined.starts_with(**t))?;
        Some((at, *title))
    })?;
    let body = &lines[at + 1..];
    // Without its choices it is only text that reads like a dialog.
    let choices = body
        .iter()
        .position(|l| l.trim_start_matches('›').trim_start().starts_with("1. Yes"))?;
    let body = &body[..choices];
    let subject = body
        .iter()
        .find_map(|l| l.strip_prefix("$ "))
        .or_else(|| body.iter().find_map(|l| l.strip_prefix("Destination: ")));
    Some(match subject {
        Some(subject) => subject.to_string(),
        // The network title names the host, so keep the whole row.
        None if lines[at].starts_with(title) => lines[at].to_string(),
        None => title.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::codex_approval;

    #[test]
    fn prompt_finds_the_exec_dialog() {
        let screen = include_str!("../tests/fixtures/codex/exec.txt");
        assert_eq!(
            codex_approval(screen).as_deref(),
            Some("curl -sS https://example.com -o page.html")
        );
    }

    #[test]
    fn prompt_summarizes_a_long_command_by_its_first_line() {
        let screen = include_str!("../tests/fixtures/codex/exec_multiline.txt");
        assert_eq!(codex_approval(screen).as_deref(), Some("set -e"));
    }

    #[test]
    fn prompt_finds_the_patch_dialog() {
        let screen = include_str!("../tests/fixtures/codex/patch.txt");
        assert_eq!(
            codex_approval(screen).as_deref(),
            Some("/tmp/work/notes.txt")
        );
    }

    #[test]
    fn prompt_is_gone_once_answered() {
        let screen = include_str!("../tests/fixtures/codex/answered.txt");
        assert_eq!(codex_approval(screen), None);
    }

    // Built from the title in the Codex binary: this dialog was never captured.
    #[test]
    fn prompt_names_the_host_of_a_network_dialog() {
        let title = r#"Do you want to approve network access to "example.org"?"#;
        let screen = format!("  {title}\n\n› 1. Yes, just this once (y)\n");
        assert_eq!(codex_approval(&screen).as_deref(), Some(title));
    }

    #[test]
    fn prompt_survives_a_wrapped_title_and_a_moved_cursor() {
        let screen = "  Would you like to run the\n  following command?\n\n  $ make\n\n  \
                      1. Yes, proceed (y)\n› 2. No (esc)\n";
        assert_eq!(codex_approval(screen).as_deref(), Some("make"));
    }

    #[test]
    fn prompt_ignores_a_title_without_choices() {
        let screen = "• Would you like to run the following command?\n  \
                      Would you like to run the following command?\n\n› Ask Codex\n";
        assert_eq!(codex_approval(screen), None);
    }
}
