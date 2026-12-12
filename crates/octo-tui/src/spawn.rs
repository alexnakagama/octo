//! The new agent form: what has been typed and chosen so far. Pure state;
//! nothing here knows about the app or the terminal.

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
    Worktree,
}

impl Field {
    pub fn next(self) -> Field {
        match self {
            Field::Task => Field::Agent,
            Field::Agent => Field::Name,
            Field::Name => Field::Worktree,
            Field::Worktree => Field::Task,
        }
    }

    pub fn prev(self) -> Field {
        match self {
            Field::Task => Field::Worktree,
            Field::Agent => Field::Task,
            Field::Name => Field::Agent,
            Field::Worktree => Field::Name,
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
    /// Give the agent its own git worktree.
    pub worktree: bool,
    pub field: Field,
    /// The pane to split for the new agent, and how.
    pub split: Option<(PaneId, Dir)>,
}

impl SpawnForm {
    pub fn new(profile: usize, worktree: bool, split: Option<(PaneId, Dir)>) -> Self {
        SpawnForm {
            task: String::new(),
            profile,
            name: None,
            worktree,
            field: Field::Task,
            split,
        }
    }

    /// The name to give the agent: the edited one, else one from the task.
    pub fn name(&self) -> Option<String> {
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .or_else(|| suggest_name(&self.task))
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
            Field::Agent | Field::Worktree => {}
        }
    }

    /// Starts a new line of the task; the other fields have only one.
    pub fn newline(&mut self) {
        if self.field == Field::Task {
            self.task.push('\n');
        }
    }

    /// Adds pasted text to the name if it has the focus, else to the task.
    pub fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let chars = text
            .chars()
            .filter(|&c| !c.is_control() || matches!(c, '\n' | '\t'));
        if self.field == Field::Name {
            let flat = chars.map(|c| if c.is_control() { ' ' } else { c });
            self.edit_name().extend(flat);
        } else {
            self.task.extend(chars);
        }
    }

    /// The name as edited, starting from the suggestion on the first edit.
    fn edit_name(&mut self) -> &mut String {
        self.name
            .get_or_insert_with(|| suggest_name(&self.task).unwrap_or_default())
    }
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
            ..SpawnForm::new(0, false, None)
        }
    }

    #[test]
    fn fields_wrap_both_ways() {
        let mut field = Field::Task;
        for _ in 0..4 {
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
        for field in [Field::Agent, Field::Name, Field::Worktree] {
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
    }
}
