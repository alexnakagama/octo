//! The wording of the "Catch me up" dialog: what the transcript says, followed
//! by where the agent is now.

use octo_protocol::{ActivityKind, AgentState, CatchUp, PaneInfo};

use crate::away::plural;
use crate::review::wrap;
use crate::view::printable;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    /// May span lines and hold control characters; clean it before drawing.
    pub text: String,
}

/// The parts that have something to say, in reading order. "You asked" and
/// "Needs now" are always there.
pub fn sections(c: &CatchUp, info: &PaneInfo) -> Vec<Section> {
    let section = |title, text| Section { title, text };
    let prompt = filled(c.prompt.as_deref()).unwrap_or_else(|| "no prompt found".to_owned());
    let mut sections = vec![section("You asked", prompt)];
    sections.extend(work(c).map(|text| section("It did", text)));
    sections.extend(filled(c.message.as_deref()).map(|text| section("It said", text)));
    sections.push(section("Needs now", needs(info)));
    sections
}

/// One row of the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub text: String,
    pub title: bool,
}

/// The sections cut into rows of at most `width` columns, safe to draw: each
/// title, then its text indented, with a blank row in between.
pub fn rows(c: &CatchUp, info: &PaneInfo, width: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut push = |text: String, title| rows.push(Row { text, title });
    for (i, section) in sections(c, info).into_iter().enumerate() {
        if i > 0 {
            push(String::new(), false);
        }
        push(section.title.to_owned(), true);
        for line in section.text.lines() {
            for part in wrap(&printable(line), width.saturating_sub(2)) {
                push(format!("  {part}"), false);
            }
        }
    }
    rows
}

fn filled(text: Option<&str>) -> Option<String> {
    text.filter(|t| !t.trim().is_empty()).map(str::to_owned)
}

/// Commands run and files changed, e.g. `3 commands · 2 files: a.rs, b.rs`.
fn work(c: &CatchUp) -> Option<String> {
    let mut parts = Vec::new();
    if c.commands > 0 {
        parts.push(plural(c.commands, "command"));
    }
    if c.total_files > 0 {
        let mut names = c.files.join(", ");
        if c.total_files as usize > c.files.len() {
            names.push_str(", …");
        }
        parts.push(format!("{}: {names}", plural(c.total_files, "file")));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// What the agent is waiting on from the user, if anything.
fn needs(info: &PaneInfo) -> String {
    match info.state {
        AgentState::Waiting => match &info.activity {
            Some(a) if a.kind == ActivityKind::Permission => a.text.clone(),
            _ => "your reply".to_owned(),
        },
        AgentState::Starting | AgentState::Working => "nothing, still working".to_owned(),
        AgentState::Idle => "nothing, idle".to_owned(),
        AgentState::Exited { code: Some(code) } => format!("exited (code {code})"),
        AgentState::Exited { code: None } => "exited (killed)".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use octo_protocol::{Activity, PaneId, WorkspaceId};

    fn pane(state: AgentState) -> PaneInfo {
        PaneInfo {
            id: PaneId(1),
            workspace: WorkspaceId(1),
            name: "p1".into(),
            profile: "claude".into(),
            command: Vec::new(),
            cwd: None,
            state,
            title: None,
            branch: None,
            changes: None,
            base: None,
            overlaps: Vec::new(),
            pr: None,
            pr_status: None,
            restored: false,
            state_since: 0,
            spawned_at: 0,
            activity: None,
            todos: None,
            subagents: Vec::new(),
            queued: Vec::new(),
            usage: None,
            touched: Vec::new(),
            changed_files: Vec::new(),
            issue: None,
            order: 0,
            pinned: false,
        }
    }

    fn texts(c: &CatchUp, info: &PaneInfo) -> Vec<(&'static str, String)> {
        sections(c, info)
            .into_iter()
            .map(|s| (s.title, s.text))
            .collect()
    }

    #[test]
    fn every_part_in_reading_order() {
        let c = CatchUp {
            prompt: Some("fix the test".into()),
            message: Some("Fixed.\nIt passes now.".into()),
            commands: 3,
            files: vec!["a.rs".into(), "b.rs".into()],
            total_files: 2,
        };
        assert_eq!(
            texts(&c, &pane(AgentState::Idle)),
            [
                ("You asked", "fix the test".to_owned()),
                ("It did", "3 commands · 2 files: a.rs, b.rs".to_owned()),
                ("It said", "Fixed.\nIt passes now.".to_owned()),
                ("Needs now", "nothing, idle".to_owned()),
            ]
        );
    }

    #[test]
    fn empty_parts_are_left_out_but_a_missing_prompt_is_said() {
        let c = CatchUp {
            message: Some("  ".into()),
            ..CatchUp::default()
        };
        assert_eq!(
            texts(&c, &pane(AgentState::Working)),
            [
                ("You asked", "no prompt found".to_owned()),
                ("Needs now", "nothing, still working".to_owned()),
            ]
        );
    }

    #[test]
    fn work_counts_what_was_left_out() {
        let c = CatchUp {
            files: vec!["a.rs".into()],
            total_files: 12,
            ..CatchUp::default()
        };
        assert_eq!(work(&c).as_deref(), Some("12 files: a.rs, …"));
        let c = CatchUp {
            commands: 1,
            ..CatchUp::default()
        };
        assert_eq!(work(&c).as_deref(), Some("1 command"));
    }

    #[test]
    fn rows_are_wrapped_and_hold_no_escapes() {
        let c = CatchUp {
            prompt: Some("a\x1b[31m\r\n\tb\u{9b}".into()),
            message: Some("abcdefgh".into()),
            ..CatchUp::default()
        };
        let rows: Vec<String> = rows(&c, &pane(AgentState::Idle), 8)
            .into_iter()
            .map(|r| r.text)
            .collect();
        assert_eq!(
            rows[..7],
            [
                "You asked",
                "  a[31m",
                "      b",
                "",
                "It said",
                "  abcdef",
                "  gh"
            ]
        );
    }

    #[test]
    fn needs_follows_the_state_now() {
        let mut info = pane(AgentState::Waiting);
        assert_eq!(needs(&info), "your reply");
        info.activity = Some(Activity {
            kind: ActivityKind::TurnDone,
            text: "done".into(),
        });
        assert_eq!(needs(&info), "your reply");
        info.activity = Some(Activity {
            kind: ActivityKind::Permission,
            text: "run rm".into(),
        });
        assert_eq!(needs(&info), "run rm");
        assert_eq!(
            needs(&pane(AgentState::Exited { code: Some(2) })),
            "exited (code 2)"
        );
        assert_eq!(
            needs(&pane(AgentState::Exited { code: None })),
            "exited (killed)"
        );
    }
}
