//! Finds a Codex screen that waits for an answer on a pane's visible screen
//! (ADR 0048): an approval dialog, or the review of untrusted hooks. Codex words
//! them as below; a reworded one is simply not found.
//!
//! Also reads the numbered selection menu an agent shows, whichever agent it is.

use sha2::{Digest, Sha256};
use std::fmt::Write;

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

/// One choice of a [`Menu`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuOption {
    /// The number the agent shows next to it, from 1.
    pub n: u8,
    /// Its first row, without a trailing key hint.
    pub label: String,
}

/// A numbered selection menu on a pane's screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    /// Hash of the labels: the same wherever the cursor is.
    pub id: String,
    /// Index in `options` of the row with the cursor.
    pub selected: usize,
    pub options: Vec<MenuOption>,
}

/// Rows from the bottom of the screen that a menu's options must fit in.
const MENU_ROWS: usize = 12;

const CHECKBOXES: [&str; 5] = ["[ ]", "[✓]", "[x]", "☐", "☒"];

/// `(has the cursor, number, text)` if `line` reads like an option row.
fn option_row(line: &str) -> Option<(bool, usize, &str)> {
    let line = line.trim_start();
    let unmarked = line.strip_prefix(['❯', '›', '>']);
    let rest = unmarked.unwrap_or(line).trim_start();
    let digits = rest.find(|c: char| !c.is_ascii_digit())?;
    let n = rest[..digits].parse().ok()?;
    let text = rest[digits..].strip_prefix('.')?;
    let label = text.trim();
    if label.is_empty() || !text.starts_with(char::is_whitespace) {
        return None;
    }
    Some((unmarked.is_some(), n, label))
}

fn without_key_hint(label: &str) -> &str {
    if let Some((head, hint)) = label.strip_suffix(')').and_then(|l| l.rsplit_once(" ("))
        && (hint == "esc" || (hint.len() == 1 && hint.as_bytes()[0].is_ascii_lowercase()))
    {
        return head.trim_end();
    }
    label
}

fn is_footer(line: &str) -> bool {
    let line = line.to_lowercase();
    line.contains("esc") || line.contains("enter")
}

/// The single-choice menu at the bottom of `screen`, if it shows one. A numbered
/// list without a cursor, or with more than a footer under it, is not a menu.
pub fn menu(screen: &str) -> Option<Menu> {
    let mut lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let lines = &lines[lines.len().saturating_sub(MENU_ROWS)..];
    let first = lines
        .iter()
        .rposition(|l| matches!(option_row(l), Some((_, 1, _))))?;

    let mut options: Vec<MenuOption> = Vec::new();
    let mut selected = None;
    let mut ended = false;
    let mut footer = false;
    for line in &lines[first..] {
        match option_row(line) {
            Some((marked, n, text)) if !ended && n == options.len() + 1 => {
                if CHECKBOXES.iter().any(|c| text.starts_with(c)) {
                    return None;
                }
                if marked && selected.replace(options.len()).is_some() {
                    return None;
                }
                options.push(MenuOption {
                    n: u8::try_from(n).ok()?,
                    label: without_key_hint(text).to_string(),
                });
            }
            Some(_) => return None,
            None if line.is_empty() => ended = true,
            None if !ended && line.starts_with(char::is_whitespace) => {}
            None if is_footer(line) => (ended, footer) = (true, true),
            // Claude Code closes a dialog with a rule under its footer.
            None if footer && line.starts_with('─') => {}
            None => return None,
        }
    }
    if options.len() < 2 {
        return None;
    }

    let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
    let mut id = String::new();
    for byte in Sha256::digest(labels.join("\n")).iter().take(8) {
        let _ = write!(id, "{byte:02x}");
    }
    Some(Menu {
        id,
        selected: selected?,
        options,
    })
}

#[cfg(test)]
mod tests {
    use super::{codex_approval, menu};

    fn read(screen: &str) -> Option<(Vec<String>, usize)> {
        let menu = menu(screen)?;
        assert!(
            menu.options
                .iter()
                .map(|o| usize::from(o.n))
                .eq(1..=menu.options.len())
        );
        let labels = menu.options.into_iter().map(|o| o.label).collect();
        Some((labels, menu.selected))
    }

    fn found(labels: &[&str], selected: usize) -> Option<(Vec<String>, usize)> {
        Some((labels.iter().map(|l| l.to_string()).collect(), selected))
    }

    #[test]
    fn prompt_menu_of_a_question() {
        let screen = include_str!("../tests/fixtures/claude/question.txt");
        let labels = [
            "SQLite",
            "Flat JSON files",
            "Postgres",
            "Type something else",
        ];
        assert_eq!(read(screen), found(&labels, 0));
    }

    #[test]
    fn prompt_menu_of_a_plan_approval() {
        let screen = include_str!("../tests/fixtures/claude/plan.txt");
        let labels = [
            "Yes, and use auto mode",
            "Yes, manually approve edits",
            "Tell Claude what to change",
        ];
        assert_eq!(read(screen), found(&labels, 0));
    }

    #[test]
    fn prompt_menu_of_a_permission_prompt() {
        let screen = include_str!("../tests/fixtures/claude/permission.txt");
        let labels = [
            "Yes",
            "Yes, and always allow access to",
            "Yes, and switch to auto mode · auto mode handles these prompts for you",
            "No",
        ];
        assert_eq!(read(screen), found(&labels, 0));
    }

    #[test]
    fn prompt_menu_of_a_codex_approval() {
        let screen = include_str!("../tests/fixtures/codex/exec.txt");
        let labels = [
            "Yes, proceed",
            "Yes, and don't ask again for commands that start with `curl -sS https://",
            "No, and tell Codex what to do differently",
        ];
        assert_eq!(read(screen), found(&labels, 0));
    }

    #[test]
    fn prompt_menu_is_not_a_list_in_the_output() {
        let screen = include_str!("../tests/fixtures/claude/output_list.txt");
        assert_eq!(menu(screen), None);
        assert_eq!(
            menu(include_str!("../tests/fixtures/codex/answered.txt")),
            None
        );
    }

    #[test]
    fn prompt_menu_refuses_checkboxes_gaps_and_two_cursors() {
        assert_eq!(menu("❯ 1. [ ] One\n  2. [✓] Two\n"), None);
        assert_eq!(menu("❯ 1. One\n  3. Three\n"), None);
        assert_eq!(menu("❯ 1. One\n❯ 2. Two\n"), None);
        assert_eq!(menu("❯ 1. Only\n"), None);
        // A rule without a footer above it is the edge of an input box.
        assert_eq!(menu("❯ 1. One\n  2. Two\n\n────\n"), None);
    }

    #[test]
    fn prompt_menu_id_ignores_the_cursor() {
        let first = menu("❯ 1. One\n  2. Two\n").unwrap();
        let second = menu("  1. One\n❯ 2. Two\n").unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(first.id.len(), 16);
        assert_ne!(first.id, menu("❯ 1. One\n  2. Other\n").unwrap().id);
    }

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
