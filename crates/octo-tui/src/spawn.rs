//! The new agent form: what has been typed and chosen so far. Pure state;
//! nothing here knows about the app or the terminal.

use std::path::Path;

use octo_protocol::PaneId;

use crate::split::Dir;

/// Most words and characters of a name suggested from the task.
const NAME_WORDS: usize = 4;
const NAME_CHARS: usize = 28;
/// Words that say little about a task.
const SKIPPED: [&str; 5] = ["a", "an", "the", "to", "and"];

/// The fields of the form, from top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Task,
    Agent,
    Name,
    Folder,
    Worktree,
}

impl Field {
    pub fn next(self) -> Field {
        match self {
            Field::Task => Field::Agent,
            Field::Agent => Field::Name,
            Field::Name => Field::Folder,
            Field::Folder => Field::Worktree,
            Field::Worktree => Field::Task,
        }
    }

    pub fn prev(self) -> Field {
        match self {
            Field::Task => Field::Worktree,
            Field::Agent => Field::Task,
            Field::Name => Field::Agent,
            Field::Folder => Field::Name,
            Field::Worktree => Field::Folder,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnForm {
    pub task: String,
    /// Index into the profiles the server offers.
    pub profile: usize,
    /// `None` until edited; the name then follows the task.
    pub name: Option<String>,
    /// `None` until edited.
    pub folder: Option<String>,
    /// Where the agent starts unless the folder is edited.
    pub default_folder: Option<String>,
    /// Give the agent its own git worktree.
    pub worktree: bool,
    pub field: Field,
    /// The pane to split for the new agent, and how.
    pub split: Option<(PaneId, Dir)>,
    /// The GitHub issues to start an agent on each, or none. With issues the
    /// task is a note added to them, the name comes from the issue, and the
    /// folder and worktree are fixed.
    pub issues: Vec<u64>,
    /// The prefix key was the last one pressed.
    pub prefixed: bool,
}

impl SpawnForm {
    pub fn new(
        profile: usize,
        worktree: bool,
        split: Option<(PaneId, Dir)>,
        default_folder: Option<String>,
    ) -> Self {
        SpawnForm {
            task: String::new(),
            profile,
            name: None,
            folder: None,
            default_folder,
            worktree,
            field: Field::Task,
            split,
            issues: Vec::new(),
            prefixed: false,
        }
    }

    /// A form to start an agent on each of `issues`, listed at `folder`.
    pub fn for_issues(profile: usize, folder: Option<String>, issues: Vec<u64>) -> Self {
        SpawnForm {
            issues,
            ..SpawnForm::new(profile, true, None, folder)
        }
    }

    /// Whether `field` can be edited.
    pub fn editable(&self, field: Field) -> bool {
        self.issues.is_empty() || matches!(field, Field::Task | Field::Agent)
    }

    pub fn next_field(&mut self) {
        self.field = self.field.next();
        while !self.editable(self.field) {
            self.field = self.field.next();
        }
    }

    pub fn prev_field(&mut self) {
        self.field = self.field.prev();
        while !self.editable(self.field) {
            self.field = self.field.prev();
        }
    }

    /// The name to give the agent: the edited one, else one from the task.
    /// An agent started on an issue is named after it.
    pub fn name(&self) -> Option<String> {
        if !self.issues.is_empty() {
            return None;
        }
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .or_else(|| suggest_name(&self.task))
    }

    /// The folder to start the agent in: the edited one, else the default.
    /// `~` is `home`, and a relative folder is inside the default.
    pub fn folder(&self, home: Option<&str>) -> Option<String> {
        let typed = self.folder.as_deref().map(str::trim).unwrap_or_default();
        if typed.is_empty() {
            return self.default_folder.clone();
        }
        let tilde = match typed.strip_prefix('~') {
            Some("") => home.map(str::to_owned),
            Some(rest) => rest
                .strip_prefix('/')
                .zip(home)
                .map(|(rest, home)| join(home, rest)),
            None => None,
        };
        let folder = tilde.unwrap_or_else(|| match &self.default_folder {
            Some(default) => join(default, typed),
            None => typed.to_owned(),
        });
        Some(folder)
    }

    /// The task to start the agent on.
    pub fn prompt(&self) -> Option<String> {
        let task = self.task.trim();
        (!task.is_empty()).then(|| task.to_owned())
    }

    pub fn type_char(&mut self, c: char) {
        if c.is_control() {
            return;
        }
        match self.field {
            Field::Task => self.task.push(c),
            Field::Name => self.edit_name().push(c),
            Field::Folder => self.edit_folder().push(c),
            Field::Agent | Field::Worktree => {}
        }
    }

    pub fn backspace(&mut self) {
        match self.field {
            Field::Task => {
                self.task.pop();
            }
            Field::Name => {
                self.edit_name().pop();
            }
            Field::Folder => {
                self.edit_folder().pop();
            }
            Field::Agent | Field::Worktree => {}
        }
    }

    /// Empties the folder or the name, whichever has the focus.
    pub fn clear_field(&mut self) {
        match self.field {
            Field::Name => self.name = Some(String::new()),
            Field::Folder => self.folder = Some(String::new()),
            Field::Task | Field::Agent | Field::Worktree => {}
        }
    }

    /// Starts a new line of the task; the other fields have only one.
    pub fn newline(&mut self) {
        if self.field == Field::Task {
            self.task.push('\n');
        }
    }

    /// Adds pasted text to the name or folder if it has the focus, else to
    /// the task.
    pub fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let chars = text
            .chars()
            .filter(|&c| !c.is_control() || matches!(c, '\n' | '\t'));
        let flat = |c: char| if c.is_control() { ' ' } else { c };
        match self.field {
            Field::Name => self.edit_name().extend(chars.map(flat)),
            Field::Folder => self.edit_folder().extend(chars.map(flat)),
            Field::Task | Field::Agent | Field::Worktree => self.task.extend(chars),
        }
    }

    /// The name as edited, starting from the suggestion on the first edit.
    fn edit_name(&mut self) -> &mut String {
        self.name
            .get_or_insert_with(|| suggest_name(&self.task).unwrap_or_default())
    }

    /// The folder as edited, starting from the default on the first edit.
    fn edit_folder(&mut self) -> &mut String {
        self.folder
            .get_or_insert_with(|| self.default_folder.clone().unwrap_or_default())
    }
}

fn join(dir: &str, path: &str) -> String {
    Path::new(dir).join(path).to_string_lossy().into_owned()
}

/// A short name for an agent working on `task`: its first words, lowercase and
/// joined by `-`.
pub fn suggest_name(task: &str) -> Option<String> {
    let mut name = String::new();
    let words = task
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| !w.is_empty() && !SKIPPED.contains(&w.as_str()))
        .take(NAME_WORDS);
    for word in words {
        if name.is_empty() {
            name.extend(word.chars().take(NAME_CHARS));
        } else if name.chars().count() + 1 + word.chars().count() <= NAME_CHARS {
            name.push('-');
            name.push_str(&word);
        } else {
            break;
        }
    }
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(field: Field) -> SpawnForm {
        SpawnForm {
            field,
            ..SpawnForm::new(0, false, None, Some("/work".into()))
        }
    }

    #[test]
    fn an_issue_form_only_edits_the_note_and_the_agent() {
        let mut f = SpawnForm::for_issues(0, Some("/work".into()), vec![142]);
        assert!(f.worktree);
        f.next_field();
        assert_eq!(f.field, Field::Agent);
        f.next_field();
        assert_eq!(f.field, Field::Task);
        f.prev_field();
        assert_eq!(f.field, Field::Agent);
        f.task = "keep it small".into();
        assert_eq!(f.name(), None);
    }

    #[test]
    fn fields_wrap_both_ways() {
        let mut field = Field::Task;
        for _ in 0..5 {
            assert_eq!(field.next().prev(), field);
            field = field.next();
        }
        assert_eq!(field, Field::Task);
        assert_eq!(field.prev(), Field::Worktree);
    }

    #[test]
    fn name_is_suggested_from_the_task() {
        assert_eq!(
            suggest_name("Fix the login bug, and add a test").as_deref(),
            Some("fix-login-bug-add")
        );
        assert_eq!(
            suggest_name("Investigate intermittent authentication failures").as_deref(),
            Some("investigate-intermittent")
        );
        assert_eq!(suggest_name(&"x".repeat(40)), Some("x".repeat(28)));
        assert_eq!(suggest_name(""), None);
        assert_eq!(suggest_name("to the … !"), None);
    }

    #[test]
    fn edited_name_wins_and_starts_from_the_suggestion() {
        let mut f = form(Field::Task);
        f.paste("fix login");
        assert_eq!(f.name, None);
        f.field = Field::Name;
        f.type_char('2');
        assert_eq!(f.name().as_deref(), Some("fix-login2"));
        for _ in 0..20 {
            f.backspace();
        }
        // A blank name falls back to the suggestion.
        assert_eq!(f.name().as_deref(), Some("fix-login"));
        f.type_char('x');
        assert_eq!(f.name().as_deref(), Some("x"));
    }

    #[test]
    fn prompt_is_trimmed_and_optional() {
        let mut f = form(Field::Task);
        assert_eq!(f.prompt(), None);
        f.newline();
        assert_eq!(f.prompt(), None);
        f.type_char('a');
        f.newline();
        f.type_char('b');
        f.newline();
        assert_eq!(f.prompt().as_deref(), Some("a\nb"));
    }

    #[test]
    fn newline_is_for_the_task_only() {
        for field in [Field::Agent, Field::Name, Field::Folder, Field::Worktree] {
            let mut f = form(field);
            f.newline();
            assert_eq!(f, form(field));
        }
    }

    #[test]
    fn paste_keeps_lines_in_the_task_and_flattens_the_name() {
        for field in [Field::Task, Field::Agent, Field::Worktree] {
            let mut f = form(field);
            f.paste("a\r\nb\rc\td\x1b\x07");
            assert_eq!(f.task, "a\nb\nc\td");
        }
        let mut f = form(Field::Name);
        f.paste("a\r\nb\tc");
        assert_eq!(f.name.as_deref(), Some("a b c"));
        assert_eq!(f.task, "");

        let mut f = form(Field::Folder);
        f.clear_field();
        f.paste("/a b\n");
        assert_eq!(f.folder.as_deref(), Some("/a b "));
        assert_eq!(f.folder(None).as_deref(), Some("/a b"));
        assert_eq!(f.task, "");
    }

    #[test]
    fn folder_is_the_default_until_edited() {
        let mut f = form(Field::Folder);
        assert_eq!(f.folder(None).as_deref(), Some("/work"));
        f.type_char('2');
        assert_eq!(f.folder.as_deref(), Some("/work2"));
        f.backspace();
        f.backspace();
        assert_eq!(f.folder(None).as_deref(), Some("/wor"));
        f.clear_field();
        assert_eq!(f.folder.as_deref(), Some(""));
        assert_eq!(f.folder(None).as_deref(), Some("/work"));
    }

    #[test]
    fn folder_expands_home_and_joins_relative_paths() {
        let home = Some("/home/u");
        for (typed, folder) in [
            ("/abs", "/abs"),
            ("~", "/home/u"),
            ("~/code", "/home/u/code"),
            ("sub/dir", "/work/sub/dir"),
            ("~other", "/work/~other"),
        ] {
            let mut f = form(Field::Folder);
            f.folder = Some(typed.into());
            assert_eq!(f.folder(home).as_deref(), Some(folder), "{typed}");
        }
    }

    #[test]
    fn clearing_the_name_brings_back_the_suggestion() {
        let mut f = form(Field::Task);
        f.paste("fix login");
        f.field = Field::Name;
        f.clear_field();
        assert_eq!(f.name.as_deref(), Some(""));
        assert_eq!(f.name().as_deref(), Some("fix-login"));
    }
}
