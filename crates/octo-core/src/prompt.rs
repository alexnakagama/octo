//! Finds a Codex screen that waits for an answer on a pane's visible screen
//! (ADR 0048): an approval dialog, or the review of untrusted hooks. Codex words
//! them as below; a reworded one is simply not found.
//!
//! Also reads the selection menu an agent shows, whichever agent it is: numbered,
//! or a cursor over unnumbered rows such as Claude Code's folder trust dialog.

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

/// A selection menu on a pane's screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    /// Hash of the labels: the same wherever the cursor is.
    pub id: String,
    /// Index in `options` of the row with the cursor; `options.len()` when it
    /// is on the confirming row of a menu of checkboxes.
    pub selected: usize,
    pub options: Vec<MenuOption>,
    /// The agent shows the numbers, so typing one picks its option. Without
    /// them, `n` is only the position, and the arrow keys and Enter pick it.
    pub numbered: bool,
    /// Set when each option is a checkbox, so several can be picked.
    pub checks: Option<Checks>,
}

/// The state of a menu of checkboxes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checks {
    /// Whether each option is ticked, in the order of `options`.
    pub checked: Vec<bool>,
    /// The row under the options that confirms them, such as `Submit` or `Next`.
    pub action: String,
}

/// Whether picking an option opens a text field instead of answering.
pub fn asks_for_text(label: &str) -> bool {
    let label = label.to_lowercase();
    label.starts_with("type something") || label == "other"
}

/// Rows from the bottom of the screen that a menu without numbers must fit in.
/// A numbered menu may take the whole screen: options with long descriptions
/// run past any fixed count, and the rows under its first option are checked.
const MENU_ROWS: usize = 12;

/// The most options of a menu without numbers.
const CURSOR_OPTIONS: usize = 9;

/// A checkbox in front of an option's label, and whether it is ticked.
const CHECKBOXES: [(&str, bool); 6] = [
    ("[ ]", false),
    ("☐", false),
    ("[✔]", true),
    ("[✓]", true),
    ("[x]", true),
    ("☒", true),
];

/// `(ticked, rest of the label)` if `text` starts with a checkbox.
fn checkbox(text: &str) -> Option<(bool, &str)> {
    CHECKBOXES
        .iter()
        .find_map(|(mark, ticked)| Some((*ticked, text.strip_prefix(mark)?.trim_start())))
}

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
    let (options, selected, numbered, checks) = match numbered_menu(&lines) {
        Some((options, selected, checks)) => (options, selected, true, checks),
        None => {
            let (options, selected) = cursor_menu(&lines[lines.len().saturating_sub(MENU_ROWS)..])?;
            (options, selected, false, None)
        }
    };

    let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
    let mut id = String::new();
    for byte in Sha256::digest(labels.join("\n")).iter().take(8) {
        let _ = write!(id, "{byte:02x}");
    }
    Some(Menu {
        id,
        selected,
        options,
        numbered,
        checks,
    })
}

/// The options of a numbered menu in `lines`, the index of the one with the
/// cursor, and for a menu of checkboxes their state.
fn numbered_menu(lines: &[&str]) -> Option<(Vec<MenuOption>, usize, Option<Checks>)> {
    let first = lines
        .iter()
        .rposition(|l| matches!(option_row(l), Some((_, 1, _))))?;

    let mut options: Vec<MenuOption> = Vec::new();
    let mut checked: Vec<bool> = Vec::new();
    let mut selected = None;
    let mut ended = false;
    let mut footer = false;
    // The last indented row under the options, and whether it has the cursor:
    // the confirming row of a menu of checkboxes.
    let mut last_row: Option<(usize, bool, &str, usize)> = None;
    // Where the first option's label starts, checkbox included.
    let mut label_column = 0;
    for line in &lines[first..] {
        match option_row(line) {
            Some((marked, n, text)) if !ended && n == options.len() + 1 => {
                // Only the confirming row, the last one, may have the cursor.
                if last_row.is_some_and(|(_, marked, _, _)| marked) {
                    return None;
                }
                if options.is_empty() {
                    label_column = column(line, text);
                }
                let text = match checkbox(text) {
                    Some((ticked, rest)) => {
                        checked.push(ticked);
                        rest
                    }
                    None => text,
                };
                // All checkboxes or none.
                if !checked.is_empty() && checked.len() != options.len() + 1 {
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
            None if !ended && line.starts_with(char::is_whitespace) => {
                let rest = line.trim_start();
                let unmarked = rest.strip_prefix(['❯', '›', '>']);
                // The cursor may only be on one row, and only on the last one.
                if last_row.is_some_and(|(_, marked, _, _)| marked) {
                    return None;
                }
                let text = unmarked.unwrap_or(rest).trim();
                last_row = Some((options.len(), unmarked.is_some(), text, column(line, text)));
            }
            None if is_footer(line) => (ended, footer) = (true, true),
            // Claude Code closes a dialog with a rule under its footer.
            None if footer && line.starts_with('─') => {}
            None => return None,
        }
    }
    if options.len() < 2 {
        return None;
    }
    if checked.is_empty() {
        return Some((options, selected?, None));
    }
    // A menu of checkboxes needs its confirming row under the last option.
    // In line with the checkboxes; an option's description is indented further.
    let (after, marked, action, at) = last_row?;
    if after != options.len() || action.is_empty() || at != label_column {
        return None;
    }
    let selected = match (selected, marked) {
        (Some(at), false) => at,
        (None, true) => options.len(),
        _ => return None,
    };
    let checks = Checks {
        checked,
        action: action.to_string(),
    };
    Some((options, selected, Some(checks)))
}

/// The column, in characters, at which `part`, the end of `line`, starts.
fn column(line: &str, part: &str) -> usize {
    line.get(..line.len().saturating_sub(part.len()))
        .map_or(0, |head| head.chars().count())
}

/// `(column of the label, label)` if `line` is a row with the cursor and no number.
fn cursor_row(line: &str) -> Option<(usize, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let rest = line[indent..].strip_prefix(['❯', '›'])?;
    let label = rest.trim_start_matches(' ');
    let gap = rest.len() - label.len();
    if gap == 0 || label.is_empty() || option_row(line).is_some() {
        return None;
    }
    Some((indent + 1 + gap, label))
}

/// The options of a menu without numbers in `lines`, as Claude Code's folder trust
/// dialog shows: one block of rows between a blank row and the footer, one row
/// with the cursor and the others' labels in line with its label.
fn cursor_menu(lines: &[&str]) -> Option<(Vec<MenuOption>, usize)> {
    // Claude Code may close a dialog with a rule under its footer.
    let mut end = lines.len();
    while end > 0 && lines[end - 1].starts_with('─') {
        end -= 1;
    }
    let footer = end.checked_sub(1)?;
    if !is_footer(lines[footer]) {
        return None;
    }
    let bottom = lines[..footer].iter().rposition(|l| !l.is_empty())? + 1;
    // The prompt box has its footer right under it; a dialog leaves a blank row.
    if bottom == footer {
        return None;
    }
    // A block that reaches the top of what is read may go on above it.
    let top = lines[..bottom].iter().rposition(|l| l.is_empty())? + 1;
    let rows = &lines[top..bottom];
    if !(2..=CURSOR_OPTIONS).contains(&rows.len()) {
        return None;
    }

    let mut marked = rows
        .iter()
        .enumerate()
        .filter_map(|(i, l)| Some((i, cursor_row(l)?)));
    let (selected, (column, _)) = marked.next()?;
    if marked.next().is_some() {
        return None;
    }
    let mut options = Vec::with_capacity(rows.len());
    for (i, line) in rows.iter().enumerate() {
        let label = if i == selected {
            cursor_row(line)?.1
        } else {
            let label = line.trim_start_matches(' ');
            if line.len() - label.len() != column {
                return None;
            }
            label
        };
        options.push(MenuOption {
            n: u8::try_from(i + 1).ok()?,
            label: without_key_hint(label).to_string(),
        });
    }
    Some((options, selected))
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
    fn prompt_menu_of_a_question_taller_than_twelve_rows() {
        // The second question of a prompt, whose descriptions wrap.
        let screen = include_str!("../tests/fixtures/claude/question_long.txt");
        let labels = [
            "Central server",
            "Event log",
            "CRDT peer-to-peer",
            "Polling with versions",
            "Type something else",
        ];
        assert_eq!(read(screen), found(&labels, 0));
    }

    #[test]
    fn prompt_menu_high_on_the_screen_needs_only_options_under_it() {
        let options = "❯ 1. One\n  2. Two\n";
        let tall = format!("{options}{}", "     more about it\n".repeat(20));
        assert!(menu(&tall).is_some());
        // Output under the list means the agent has moved on.
        assert_eq!(menu(&format!("{options}\nDone. I picked one.\n")), None);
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
    fn prompt_menu_refuses_gaps_two_cursors_and_unconfirmed_checkboxes() {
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
    fn prompt_menu_of_checkboxes() {
        let screen = include_str!("../tests/fixtures/claude/checkboxes.txt");
        let labels = ["Logging", "Metrics", "Tracing", "Type something else"];
        assert_eq!(read(screen), found(&labels, 0));
        let checks = menu(screen).unwrap().checks.unwrap();
        assert_eq!(checks.checked, [false, true, false, false]);
        assert_eq!(checks.action, "Submit");
        // The second question of several confirms with Next.
        let next = screen.replace("       Submit", "       Next");
        assert_eq!(menu(&next).unwrap().checks.unwrap().action, "Next");
    }

    #[test]
    fn prompt_menu_of_checkboxes_with_the_cursor_on_submit() {
        let screen = include_str!("../tests/fixtures/claude/checkboxes_on_submit.txt");
        let shown = menu(screen).unwrap();
        assert_eq!(shown.selected, 4);
        assert_eq!(
            shown.id,
            menu(include_str!("../tests/fixtures/claude/checkboxes.txt"))
                .unwrap()
                .id
        );
    }

    #[test]
    fn prompt_menu_of_checkboxes_needs_its_confirming_row() {
        // The last row is a description, indented past the checkboxes.
        let screen = "❯ 1. [ ] One\n  2. [ ] Two\n         about two\n\nesc to cancel\n";
        assert_eq!(menu(screen), None);
        // Checkboxes on some options only.
        assert_eq!(
            menu("❯ 1. [ ] One\n  2. Two\n     Submit\n\nesc to cancel\n"),
            None
        );
        // The cursor on a description.
        assert_eq!(
            menu("  1. [ ] One\n❯      about\n  2. [ ] Two\n     Submit\n\nesc to cancel\n"),
            None
        );
        assert_eq!(
            menu("❯ 1. [ ] One\n❯      about\n  2. [ ] Two\n     Submit\n\nesc to cancel\n"),
            None
        );
        let ok = "❯ 1. [ ] One\n  2. [x] Two\n     Submit\n\nesc to cancel\n";
        assert_eq!(menu(ok).unwrap().checks.unwrap().checked, [false, true]);
    }

    #[test]
    fn prompt_menu_of_the_folder_trust_dialog() {
        let screen = include_str!("../tests/fixtures/claude/trust.txt");
        let labels = ["No, exit", "Yes, I trust this folder"];
        assert_eq!(read(screen), found(&labels, 0));
        assert!(!menu(screen).unwrap().numbered);
        assert!(menu("❯ 1. One\n  2. Two\n").unwrap().numbered);
    }

    #[test]
    fn prompt_menu_without_numbers_follows_the_cursor() {
        let screen = "Pick one:\n\n   One\n ❯ Two\n   Three (t)\n\n Enter to confirm\n";
        assert_eq!(read(screen), found(&["One", "Two", "Three"], 1));
    }

    #[test]
    fn prompt_menu_without_numbers_needs_its_shape() {
        let refused = |screen: &str| assert_eq!(menu(screen), None, "{screen}");
        // Claude Code's prompt box, with a footer-like status line under it.
        refused("───\n❯ Try \"fix the build\"\n───\n  esc to interrupt\n");
        refused("Text\n\n ❯ Only one\n\n Enter to confirm\n");
        // No footer, or no blank row above it.
        refused("Text\n\n ❯ One\n   Two\n");
        refused("Text\n\n ❯ One\n   Two\n Enter to confirm\n");
        // Two cursors, a row out of line, or a block that may start higher up.
        refused("Text\n\n ❯ One\n ❯ Two\n\n Enter to confirm\n");
        refused("Text\n\n ❯ One\n  Two\n\n Enter to confirm\n");
        refused(" ❯ One\n   Two\n\n Enter to confirm\n");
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
