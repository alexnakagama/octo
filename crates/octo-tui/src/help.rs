//! What the help screen lists: every key, grouped by where it works.

use crate::app::Prefix;
use crate::commands::{Entry, GROUPS};

/// A titled list of keys and what they do.
#[derive(Debug)]
pub struct Section {
    pub title: &'static str,
    pub rows: Vec<(String, &'static str)>,
}

/// The keys that aren't prefix commands. They mirror the key and mouse
/// handlers in `app.rs`.
const OTHER: &[(&str, &[(&str, &str)])] = &[
    (
        "Exited agent",
        &[("r", "resume/restart"), ("R", "start fresh")],
    ),
    (
        "Scroll",
        &[
            ("j/k ↑/↓", "line"),
            ("PgUp/PgDn", "page"),
            ("g/G", "top/bottom"),
            ("/", "search"),
            ("n/N", "next/prev match"),
            ("q/esc", "leave"),
        ],
    ),
    (
        "Diff",
        &[
            ("j/k ↑/↓", "line"),
            ("PgUp/PgDn", "page"),
            ("g/G", "top/bottom"),
            ("]/[", "next/prev file"),
            ("space", "select lines"),
            ("c", "comment"),
            ("x", "delete comment"),
            ("v", "mark viewed"),
            ("w", "side by side"),
            ("f", "file list"),
            ("s", "send comments"),
            ("R", "reload"),
            ("m", "merge"),
            ("q/esc", "close"),
        ],
    ),
    (
        "Overview",
        &[
            ("hjkl ←↓↑→", "move"),
            ("enter", "open"),
            ("r", "reply/queue"),
            ("1/2/3", "answer a prompt"),
            ("d", "deny a prompt"),
            ("q/o/esc", "close"),
        ],
    ),
    (
        "Board",
        &[
            ("hjkl ←↓↑→", "move"),
            ("enter", "focus"),
            ("v", "diff"),
            ("m", "merge"),
            ("P", "pull request"),
            ("f", "follow up"),
            ("q/B/esc", "close"),
        ],
    ),
    (
        "PR preview",
        &[
            ("enter", "paste to agent"),
            ("j/k ↑/↓", "line"),
            ("PgUp/PgDn", "page"),
            ("g/G", "top/bottom"),
            ("q/esc", "close"),
        ],
    ),
    (
        "Catch me up",
        &[
            ("j/k ↑/↓", "line"),
            ("PgUp/PgDn", "page"),
            ("g/G", "top/bottom"),
            ("q/esc/enter", "close"),
        ],
    ),
    (
        "Mouse",
        &[
            ("click", "switch to it"),
            ("click header", "zoom"),
            ("right click", "open its menu"),
            ("drag", "select and copy"),
            ("ctrl+click", "open a link"),
            ("drag divider", "resize splits"),
            ("drag sidebar edge", "resize it"),
            ("wheel", "scroll"),
        ],
    ),
];

/// Every section in reading order; the worktree commands only with `review`.
pub fn sections(prefix: &Prefix, review: bool) -> Vec<Section> {
    let mut sections: Vec<Section> = GROUPS
        .iter()
        .filter(|group| review || !group.review)
        .map(|group| Section {
            title: group.title,
            rows: group
                .entries
                .iter()
                .filter_map(|entry| match *entry {
                    Entry::One(command) => command
                        .key()
                        .map(|key| (format!("{prefix} {key}"), command.label())),
                    Entry::Palette(_) => None,
                    Entry::Keys { keys, label, .. } => Some((format!("{prefix} {keys}"), label)),
                })
                .collect(),
        })
        .collect();
    sections.push(Section {
        title: "Normal",
        rows: vec![
            ("Ctrl-↑/↓".to_owned(), "prev/next agent"),
            (format!("{prefix} :"), "command palette"),
            (format!("{prefix} {prefix}"), "send the prefix"),
            ("enter".to_owned(), "new agent, if none"),
        ],
    });
    sections.extend(OTHER.iter().map(|&(title, rows)| {
        Section {
            title,
            rows: rows
                .iter()
                .map(|&(key, what)| (key.to_owned(), what))
                .collect(),
        }
    }));
    sections
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Command;

    /// The keys listed after the prefix in the command groups.
    fn prefixed(prefix: &Prefix, review: bool) -> Vec<String> {
        let start = format!("{prefix} ");
        sections(prefix, review)
            .iter()
            .filter(|s| GROUPS.iter().any(|g| g.title == s.title))
            .flat_map(|s| &s.rows)
            .map(|(key, _)| key.strip_prefix(&start).expect("prefixed").to_owned())
            .collect()
    }

    #[test]
    fn every_command_is_listed_once() {
        let keys = prefixed(&Prefix::default(), true);
        for command in Command::all(true) {
            let Some(key) = command.key().map(String::from) else {
                continue;
            };
            let rows = keys
                .iter()
                .filter(|row| **row == key || row.split('/').any(|k| k == key))
                .count();
            assert_eq!(rows, 1, "{command:?}");
        }
    }

    #[test]
    fn rows_name_the_configured_prefix() {
        let prefix: Prefix = Prefix::parse("C-a").expect("prefix");
        let all = sections(&prefix, true);
        let rows: Vec<&str> = all
            .iter()
            .flat_map(|s| &s.rows)
            .map(|(key, _)| key.as_str())
            .collect();
        assert!(rows.contains(&"Ctrl-A ?"));
        assert!(rows.contains(&"Ctrl-A :"));
        assert!(!rows.iter().any(|row| row.contains("Ctrl-B")));
    }

    #[test]
    fn review_commands_only_with_review() {
        let titled = |review| {
            sections(&Prefix::default(), review)
                .iter()
                .any(|s| s.title == "Review")
        };
        assert!(titled(true));
        assert!(!titled(false));
    }
}
