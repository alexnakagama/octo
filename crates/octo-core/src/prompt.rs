//! Finds a Codex screen that waits for an answer on a pane's visible screen
//! (ADR 0048): an approval dialog, or the review of untrusted hooks. Codex words
//! them as below; a reworded one is simply not found.

/// A screen that waits for an answer: its title, and how its first choice starts.
struct Dialog {
    title: &'static str,
    first_choice: &'static str,
    /// What to report instead of the dialog's subject, if anything.
    summary: Option<&'static str>,
}

const fn approval(title: &'static str) -> Dialog {
    Dialog {
        title,
        first_choice: "1. Yes",
        summary: None,
    }
}

const DIALOGS: [Dialog; 6] = [
    approval("Would you like to run the following command?"),
    approval("Would you like to make the following edits?"),
    approval("Would you like to grant these permissions?"),
    approval("Would you like to send input to the existing terminal?"),
    approval("Do you want to approve network access to"),
    // Shown at startup when Codex doesn't trust a hook, including octo's own once
    // it stops accepting their trust hashes. Typing into it would pick a choice.
    Dialog {
        title: "Hooks need review",
        first_choice: "1. Review hooks",
        summary: Some("Hooks need review"),
    },
];

/// Rows a title may be wrapped over in a narrow pane.
const TITLE_ROWS: usize = 3;

/// If `screen` shows an approval dialog or the hooks review, one line saying what
/// it asks: the command, the file to be edited, or else the dialog's title.
pub fn codex_approval(screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().map(str::trim).collect();
    let (at, dialog) = (0..lines.len()).rev().find_map(|at| {
        let rows = &lines[at..lines.len().min(at + TITLE_ROWS)];
        // The title must start on this row, not on a later one.
        let joined = rows.join(" ");
        let dialog = DIALOGS
            .iter()
            .find(|d| !lines[at].is_empty() && joined.starts_with(d.title))?;
        Some((at, dialog))
    })?;
    let body = &lines[at + 1..];
    // Without its choices it is only text that reads like a dialog.
    let choices = body.iter().position(|l| {
        l.trim_start_matches('›')
            .trim_start()
            .starts_with(dialog.first_choice)
    })?;
    if let Some(summary) = dialog.summary {
        return Some(summary.to_string());
    }
    let body = &body[..choices];
    let subject = body
        .iter()
        .find_map(|l| l.strip_prefix("$ "))
        .or_else(|| body.iter().find_map(|l| l.strip_prefix("Destination: ")));
    Some(match subject {
        Some(subject) => subject.to_string(),
        // The network title names the host, so keep the whole row.
        None if lines[at].starts_with(dialog.title) => lines[at].to_string(),
        None => dialog.title.to_string(),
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
    fn prompt_finds_the_hooks_review() {
        let screen = include_str!("../tests/fixtures/codex/hooks_review.txt");
        assert_eq!(codex_approval(screen).as_deref(), Some("Hooks need review"));
    }

    #[test]
    fn prompt_ignores_hooks_review_text_in_a_reply() {
        let screen = "• Codex shows Hooks need review when a hook changes.\n  \
                      Hooks need review\n\n› 1. Yes, proceed (y)\n";
        assert_eq!(codex_approval(screen), None);
    }

    #[test]
    fn prompt_ignores_a_title_without_choices() {
        let screen = "• Would you like to run the following command?\n  \
                      Would you like to run the following command?\n\n› Ask Codex\n";
        assert_eq!(codex_approval(screen), None);
    }
}
