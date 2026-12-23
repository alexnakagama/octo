//! The prefix commands: their keys, their names and how they are grouped.

/// Something the prefix key can run. Arrows and workspace numbers aren't
/// commands: what they do depends on the key itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Spawn,
    Issues,
    Rename,
    Pin,
    Close,
    Restart,
    Next,
    Prev,
    OldestWaiting,
    QueuePrompt,
    ClearQueue,
    GoTo,
    Overview,
    Board,
    Files,
    CatchUp,
    Away,
    Diff,
    Merge,
    Update,
    PullRequest,
    FollowUp,
    Discard,
    SplitRight,
    SplitDown,
    Unsplit,
    Zoom,
    NewWorkspace,
    RenameWorkspace,
    CloseWorkspace,
    PrevWorkspace,
    NextWorkspace,
    Sidebar,
    SortSidebar,
    Scroll,
    Theme,
    PhoneView,
    Help,
    Detach,
    Quit,
}

/// One row of the prefix menu.
#[derive(Debug)]
pub enum Entry {
    One(Command),
    /// A command with no prefix key: only the palette lists it.
    Palette(Command),
    /// Several keys sharing a row.
    Keys {
        keys: &'static str,
        label: &'static str,
        commands: &'static [Command],
    },
}

/// A titled set of commands.
#[derive(Debug)]
pub struct Group {
    pub title: &'static str,
    /// Only for agents with a worktree.
    pub review: bool,
    pub entries: &'static [Entry],
}

/// The prefix commands by topic, in the order they are listed.
pub const GROUPS: &[Group] = {
    use Command as C;
    use Entry::{Keys, One, Palette};
    &[
        Group {
            title: "Agents",
            review: false,
            entries: &[
                One(C::Spawn),
                One(C::Issues),
                One(C::Rename),
                One(C::Pin),
                One(C::Close),
                Palette(C::Restart),
                Keys {
                    keys: "n/p",
                    label: "next/prev",
                    commands: &[C::Next, C::Prev],
                },
                One(C::OldestWaiting),
                Keys {
                    keys: "e/E",
                    label: "queue/clear",
                    commands: &[C::QueuePrompt, C::ClearQueue],
                },
                One(C::GoTo),
                One(C::Overview),
                One(C::Board),
                One(C::Files),
                One(C::CatchUp),
                Palette(C::Away),
            ],
        },
        Group {
            title: "Review",
            review: true,
            entries: &[
                One(C::Diff),
                One(C::Merge),
                One(C::Update),
                One(C::PullRequest),
                One(C::FollowUp),
                One(C::Discard),
            ],
        },
        Group {
            title: "Splits",
            review: false,
            entries: &[
                One(C::SplitRight),
                One(C::SplitDown),
                One(C::Unsplit),
                One(C::Zoom),
                Keys {
                    keys: "←↑↓→",
                    label: "move",
                    commands: &[],
                },
                Keys {
                    keys: "⇧←↑↓→",
                    label: "resize",
                    commands: &[],
                },
            ],
        },
        Group {
            title: "Workspaces",
            review: false,
            entries: &[
                One(C::NewWorkspace),
                One(C::RenameWorkspace),
                One(C::CloseWorkspace),
                Keys {
                    keys: "1-9",
                    label: "switch",
                    commands: &[],
                },
                Keys {
                    keys: "(/)",
                    label: "prev/next",
                    commands: &[C::PrevWorkspace, C::NextWorkspace],
                },
            ],
        },
        Group {
            title: "View & session",
            review: false,
            entries: &[
                One(C::Sidebar),
                One(C::SortSidebar),
                One(C::Scroll),
                One(C::Theme),
                One(C::PhoneView),
                One(C::Help),
                One(C::Detach),
                One(C::Quit),
            ],
        },
    ]
};

impl Command {
    /// The key that runs it after the prefix, if it has one.
    pub fn key(self) -> Option<char> {
        Some(match self {
            Self::Restart | Self::Away => return None,
            Self::Spawn => 'c',
            Self::Issues => 'I',
            Self::Rename => 'r',
            Self::Pin => '*',
            Self::Close => 'x',
            Self::Next => 'n',
            Self::Prev => 'p',
            Self::OldestWaiting => 'a',
            Self::QueuePrompt => 'e',
            Self::ClearQueue => 'E',
            Self::GoTo => 'g',
            Self::Overview => 'o',
            Self::Board => 'B',
            Self::Files => 'F',
            Self::CatchUp => 'b',
            Self::Diff => 'v',
            Self::Merge => 'm',
            Self::Update => 'u',
            Self::PullRequest => 'P',
            Self::FollowUp => 'f',
            Self::Discard => 'X',
            Self::SplitRight => '|',
            Self::SplitDown => '-',
            Self::Unsplit => '0',
            Self::Zoom => 'z',
            Self::NewWorkspace => 'C',
            Self::RenameWorkspace => ',',
            Self::CloseWorkspace => '&',
            Self::PrevWorkspace => '(',
            Self::NextWorkspace => ')',
            Self::Sidebar => 's',
            Self::SortSidebar => 'S',
            Self::Scroll => '[',
            Self::Theme => 't',
            Self::PhoneView => 'W',
            Self::Help => '?',
            Self::Detach => 'd',
            Self::Quit => 'q',
        })
    }

    /// Short name, under its group's title in the prefix menu.
    pub fn label(self) -> &'static str {
        match self {
            Self::Spawn | Self::NewWorkspace => "new",
            Self::Issues => "from issues",
            Self::Rename | Self::RenameWorkspace => "rename",
            Self::Pin => "pin",
            Self::Close | Self::CloseWorkspace => "close",
            Self::Restart => "restart",
            Self::Next | Self::NextWorkspace => "next",
            Self::Prev | Self::PrevWorkspace => "prev",
            Self::OldestWaiting => "oldest waiting",
            Self::QueuePrompt => "queue prompt",
            Self::ClearQueue => "clear queue",
            Self::GoTo => "go to",
            Self::Overview => "overview",
            Self::Board => "board",
            Self::Files => "files",
            Self::CatchUp => "catch me up",
            Self::Away => "away digest",
            Self::Diff => "diff",
            Self::Merge => "merge",
            Self::Update => "update",
            Self::PullRequest => "pull request",
            Self::FollowUp => "PR follow-up",
            Self::Discard => "discard",
            Self::SplitRight => "split right",
            Self::SplitDown => "split down",
            Self::Unsplit => "unsplit",
            Self::Zoom => "zoom",
            Self::Sidebar => "sidebar",
            Self::SortSidebar => "sort sidebar",
            Self::Scroll => "scroll",
            Self::Theme => "theme",
            Self::PhoneView => "phone view",
            Self::Help => "help",
            Self::Detach => "detach",
            Self::Quit => "quit",
        }
    }

    /// Full name, readable on its own.
    pub fn title(self) -> &'static str {
        match self {
            Self::Spawn => "New agent",
            Self::Issues => "New agents from issues",
            Self::Rename => "Rename agent",
            Self::Pin => "Pin or unpin agent",
            Self::Close => "Close agent",
            Self::Restart => "Restart agent",
            Self::Next => "Next agent",
            Self::Prev => "Previous agent",
            Self::OldestWaiting => "Oldest waiting agent",
            Self::QueuePrompt => "Queue prompt",
            Self::ClearQueue => "Clear queue",
            Self::GoTo => "Go to",
            Self::Overview => "Overview",
            Self::Board => "Board",
            Self::Files => "Files",
            Self::CatchUp => "Catch me up",
            Self::Away => "While you were away",
            Self::Diff => "Review diff",
            Self::Merge => "Merge branch",
            Self::Update => "Update branch",
            Self::PullRequest => "Pull request",
            Self::FollowUp => "PR follow-up",
            Self::Discard => "Discard worktree",
            Self::SplitRight => "Split right",
            Self::SplitDown => "Split down",
            Self::Unsplit => "Unsplit",
            Self::Zoom => "Zoom",
            Self::NewWorkspace => "New workspace",
            Self::RenameWorkspace => "Rename workspace",
            Self::CloseWorkspace => "Close workspace",
            Self::PrevWorkspace => "Previous workspace",
            Self::NextWorkspace => "Next workspace",
            Self::Sidebar => "Toggle sidebar",
            Self::SortSidebar => "Sort sidebar",
            Self::Scroll => "Scroll back",
            Self::Theme => "Change theme",
            Self::PhoneView => "Phone view",
            Self::Help => "Show all keys",
            Self::Detach => "Detach",
            Self::Quit => "Quit",
        }
    }

    /// The command of a key pressed after the prefix.
    pub fn from_key(key: char) -> Option<Self> {
        match key {
            'j' => Some(Self::Next),
            'k' => Some(Self::Prev),
            _ => Self::all(true).find(|c| c.key() == Some(key)),
        }
    }

    /// Every command in `GROUPS` order; the review ones only with `review`.
    pub fn all(review: bool) -> impl Iterator<Item = Self> {
        GROUPS
            .iter()
            .filter(move |g| review || !g.review)
            .flat_map(|g| g.entries)
            .flat_map(|entry| match entry {
                Entry::One(command) | Entry::Palette(command) => std::slice::from_ref(command),
                Entry::Keys { commands, .. } => commands,
            })
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_key_maps_back_to_its_command() {
        for command in Command::all(true) {
            if let Some(key) = command.key() {
                assert_eq!(Command::from_key(key), Some(command));
            }
        }
        assert_eq!(Command::from_key('j'), Some(Command::Next));
        assert_eq!(Command::from_key('k'), Some(Command::Prev));
    }

    #[test]
    fn keys_are_unique() {
        let mut keys = HashSet::from(['j', 'k']);
        for command in Command::all(true) {
            if let Some(key) = command.key() {
                assert!(keys.insert(key), "{command:?} reuses a key");
            }
        }
    }

    #[test]
    fn review_commands_need_a_worktree() {
        assert!(Command::all(true).any(|c| c == Command::Merge));
        assert!(!Command::all(false).any(|c| c == Command::Merge));
    }
}
