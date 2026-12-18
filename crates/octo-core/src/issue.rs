//! Reading GitHub issues with the `gh` CLI, and turning one into the prompt an
//! agent starts with. Nothing here writes to GitHub.

use std::path::Path;

use octo_protocol::IssueSummary;
use serde::Deserialize;

use crate::pr::{parse, run_gh_in};
use crate::worktree::WorktreeError;

/// Most characters of an issue's body that go into the prompt.
const MAX_BODY: usize = 20_000;
/// Comments that go into the prompt, counted from the newest.
const MAX_COMMENTS: usize = 5;
/// Most bytes of GitHub's text in a prompt: it is passed as one command line
/// argument, which Linux limits to 128 KiB.
const MAX_TEXT_BYTES: usize = 100_000;
/// Longest part of a [`slug`] taken from the title.
const MAX_SLUG: usize = 40;

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Issue {
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub body: String,
    pub url: String,
    /// Oldest first.
    #[serde(default)]
    pub comments: Vec<Comment>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Comment {
    /// Missing for a deleted account.
    pub author: Option<User>,
    pub body: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct User {
    pub login: String,
}

/// The open issues of the repository `dir` is in.
pub(crate) fn list(gh: &Path, dir: &Path) -> Result<Vec<IssueSummary>, WorktreeError> {
    #[derive(Deserialize)]
    struct Label {
        name: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Listed {
        number: u64,
        title: String,
        labels: Vec<Label>,
        assignees: Vec<User>,
        updated_at: String,
    }
    let listed = run_gh_in(
        gh,
        dir,
        &[
            "issue",
            "list",
            "--state",
            "open",
            "--limit",
            "100",
            "--json",
            "number,title,labels,assignees,updatedAt",
        ],
        "",
    )?;
    let listed: Vec<Listed> = parse(&listed)?;
    Ok(listed
        .into_iter()
        .map(|i| IssueSummary {
            number: i.number,
            title: i.title,
            labels: i.labels.into_iter().map(|l| l.name).collect(),
            assignees: i.assignees.into_iter().map(|u| u.login).collect(),
            updated: i.updated_at,
        })
        .collect())
}

pub(crate) fn fetch(gh: &Path, dir: &Path, number: u64) -> Result<Issue, WorktreeError> {
    let number = number.to_string();
    let viewed = run_gh_in(
        gh,
        dir,
        &[
            "issue",
            "view",
            &number,
            "--json",
            "number,title,body,url,comments",
        ],
        "",
    )?;
    parse(&viewed)
}

/// The prompt an agent starts with: the issue, its newest comments, and `note`
/// from whoever started it.
pub(crate) fn prompt(issue: &Issue, note: Option<&str>) -> String {
    let mut text = format!("GitHub issue #{}: {}", issue.number, issue.title);
    let body = clean(&issue.body);
    if !body.is_empty() {
        text.push_str("\n\n");
        match body.char_indices().nth(MAX_BODY) {
            Some((end, _)) => {
                text.push_str(&body[..end]);
                text.push_str("\n[truncated]");
            }
            None => text.push_str(&body),
        }
    }
    let skipped = issue.comments.len().saturating_sub(MAX_COMMENTS);
    for comment in &issue.comments[skipped..] {
        let author = comment.author.as_ref().map_or("ghost", |a| &a.login);
        text.push_str(&format!(
            "\n\nComment by {author}:\n{}",
            clean(&comment.body)
        ));
    }
    let mut text = clean(&text);
    if text.len() > MAX_TEXT_BYTES {
        let end = (0..=MAX_TEXT_BYTES)
            .rev()
            .find(|&i| text.is_char_boundary(i))
            .unwrap_or(0);
        text.truncate(end);
        text.push_str("\n[truncated]");
    }
    text.push_str(&format!("\n\n{}", issue.url));
    if let Some(note) = note.map(str::trim).filter(|n| !n.is_empty()) {
        text.push_str(&format!("\n\n{note}"));
    }
    text
}

/// Drops control characters, other than line breaks and tabs, from text that
/// others wrote.
fn clean(text: &str) -> String {
    let text: String = text
        .chars()
        .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
        .collect();
    text.trim().to_string()
}

/// The name of the pane and branch for an issue: `issue-142-fix-login-redirect`.
pub(crate) fn slug(issue: &Issue) -> String {
    let words: Vec<String> = issue
        .title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let mut title = words.join("-");
    // ASCII only, so any byte is a character boundary.
    title.truncate(MAX_SLUG);
    let title = title.trim_end_matches('-');
    match title {
        "" => format!("issue-{}", issue.number),
        title => format!("issue-{}-{title}", issue.number),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pr::tests::Fixture;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn issue(title: &str, body: &str) -> Issue {
        Issue {
            number: 142,
            title: title.into(),
            body: body.into(),
            url: "https://github.com/o/r/issues/142".into(),
            comments: Vec::new(),
        }
    }

    #[test]
    fn list_reads_the_open_issues() -> TestResult {
        let fixture = Fixture::new()?;
        fixture.set(
            "list",
            r#"[{"number":3,"title":"Crash","labels":[{"name":"bug"}],
                "assignees":[{"login":"ana"}],"updatedAt":"2026-12-01T10:00:00Z"}]"#,
        )?;
        let issues = list(&fixture.gh(), fixture.repo.path())?;
        assert_eq!(
            issues,
            [IssueSummary {
                number: 3,
                title: "Crash".into(),
                labels: vec!["bug".into()],
                assignees: vec!["ana".into()],
                updated: "2026-12-01T10:00:00Z".into(),
            }]
        );
        Ok(())
    }

    #[test]
    fn fetch_reads_one_issue() -> TestResult {
        let fixture = Fixture::new()?;
        fixture.set(
            "issue",
            r#"{"number":142,"title":"Fix","body":"It breaks","url":"u",
                "comments":[{"author":{"login":"ana"},"body":"me too"}]}"#,
        )?;
        let issue = fetch(&fixture.gh(), fixture.repo.path(), 142)?;
        assert_eq!(
            prompt(&issue, None),
            "GitHub issue #142: Fix\n\nIt breaks\n\nComment by ana:\nme too\n\nu"
        );
        Ok(())
    }

    #[test]
    fn prompt_keeps_the_newest_comments_and_the_note() {
        let mut issue = issue("Fix", "a\r\nb\u{1b}[31m");
        issue.comments = (1..=7)
            .map(|n| Comment {
                author: None,
                body: format!("comment {n}"),
            })
            .collect();
        let text = prompt(&issue, Some("only the CLI"));
        assert!(text.contains("\n\na\nb[31m\n\n"), "{text}");
        assert!(!text.contains("comment 2") && text.contains("comment 3"));
        assert!(text.ends_with("/issues/142\n\nonly the CLI"), "{text}");
    }

    #[test]
    fn prompt_caps_long_text() {
        let mut long = issue("Fix", &"é".repeat(MAX_BODY + 1));
        let text = prompt(&long, None);
        assert_eq!(text.matches('é').count(), MAX_BODY);
        assert!(text.contains("[truncated]"));

        long.comments = vec![Comment {
            author: None,
            body: "é".repeat(MAX_TEXT_BYTES),
        }];
        let text = prompt(&long, None);
        assert!(text.len() < MAX_TEXT_BYTES + 100, "{}", text.len());
        assert!(text.ends_with(&long.url));
    }

    #[test]
    fn slug_comes_from_the_title() {
        assert_eq!(
            slug(&issue("Fix: login/redirect!", "")),
            "issue-142-fix-login-redirect"
        );
        assert_eq!(slug(&issue("¿¡", "")), "issue-142");
        let long = slug(&issue(&"word ".repeat(20), ""));
        assert!(long.len() <= "issue-142-".len() + MAX_SLUG && !long.ends_with('-'));
    }
}
