//! What an agent did since its latest prompt, read from its transcript. Both
//! formats are undocumented, so unknown records are skipped.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use octo_protocol::CatchUp;
use serde_json::Value;

/// How much of the end of a transcript is read.
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_PROMPT: usize = 500;
const MAX_MESSAGE: usize = 4000;
const MAX_FILES: usize = 8;

/// Reads the transcript at `path`. Files keep the paths the agent gave.
pub(crate) fn read(path: &Path) -> io::Result<CatchUp> {
    read_up_to(path, MAX_BYTES)
}

fn read_up_to(path: &Path, max: u64) -> io::Result<CatchUp> {
    // Checked before opening: opening a FIFO would block.
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "transcript is not a regular file",
        ));
    }
    let mut file = File::open(path)?;
    // One byte early, to tell whether the first line read is a whole one.
    let start = meta.len().saturating_sub(max.saturating_add(1));
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(max.saturating_add(1)).read_to_end(&mut bytes)?;

    let mut lines = bytes.split(|&b| b == b'\n');
    if start > 0 {
        lines.next();
    }
    let mut since = Since::default();
    for line in lines {
        if let Ok(record) = serde_json::from_slice::<Value>(line) {
            since.record(&record);
        }
    }
    Ok(since.finish())
}

/// What has been seen since the latest prompt.
#[derive(Default)]
struct Since {
    prompt: Option<String>,
    message: Option<String>,
    commands: u32,
    /// Newest last, without repeats.
    files: Vec<String>,
}

impl Since {
    fn record(&mut self, record: &Value) {
        match record["type"].as_str() {
            Some("user") => {
                if let Some(prompt) = claude_prompt(record) {
                    self.ask(&prompt);
                }
            }
            Some("assistant") if record["isSidechain"] != true => self.claude_reply(record),
            Some("event_msg") if record["payload"]["type"] == "item_completed" => {
                self.codex_item(&record["payload"]["item"]);
            }
            _ => {}
        }
    }

    fn ask(&mut self, prompt: &str) {
        *self = Self {
            prompt: Some(cut(prompt, MAX_PROMPT)),
            ..Self::default()
        };
    }

    fn say(&mut self, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            self.message = Some(cut(text, MAX_MESSAGE));
        }
    }

    fn touch(&mut self, path: &str) {
        if !path.is_empty() {
            self.files.retain(|file| file != path);
            self.files.push(path.to_owned());
        }
    }

    fn claude_reply(&mut self, record: &Value) {
        for block in record["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
        {
            match block["type"].as_str() {
                Some("text") => self.say(block["text"].as_str().unwrap_or_default()),
                Some("tool_use") => {
                    let key = match block["name"].as_str() {
                        Some("Bash") => {
                            self.commands = self.commands.saturating_add(1);
                            continue;
                        }
                        Some("Edit" | "Write" | "MultiEdit") => "file_path",
                        Some("NotebookEdit") => "notebook_path",
                        _ => continue,
                    };
                    self.touch(block["input"][key].as_str().unwrap_or_default());
                }
                _ => {}
            }
        }
    }

    fn codex_item(&mut self, item: &Value) {
        match item["type"].as_str() {
            Some("UserMessage") => {
                let text = texts(&item["content"]);
                if !text.is_empty() {
                    self.ask(&text);
                }
            }
            Some("AgentMessage") => self.say(&texts(&item["content"])),
            Some("CommandExecution") => self.commands = self.commands.saturating_add(1),
            Some("FileChange") => {
                for path in item["changes"].as_object().into_iter().flatten() {
                    self.touch(path.0);
                }
            }
            _ => {}
        }
    }

    fn finish(mut self) -> CatchUp {
        let total_files = u32::try_from(self.files.len()).unwrap_or(u32::MAX);
        self.files.reverse();
        self.files.truncate(MAX_FILES);
        CatchUp {
            prompt: self.prompt,
            message: self.message,
            commands: self.commands,
            files: self.files,
            total_files,
        }
    }
}

/// The `text` of every block that has one, a line apart.
fn texts(blocks: &Value) -> String {
    let texts: Vec<_> = blocks
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["text"].as_str())
        .collect();
    texts.join("\n").trim().to_owned()
}

/// The prompt in a Claude `user` record, if a person typed one: the same
/// records also carry tool results and text Claude Code wrote itself.
fn claude_prompt(record: &Value) -> Option<String> {
    let flagged = ["isMeta", "isSidechain", "isCompactSummary"]
        .iter()
        .any(|&flag| record[flag] == true);
    let by_other = record["origin"]["kind"]
        .as_str()
        .is_some_and(|kind| kind != "human");
    if flagged || by_other {
        return None;
    }
    let content = &record["message"]["content"];
    let text = match content {
        Value::String(text) => text.trim().to_owned(),
        Value::Array(blocks) if blocks.iter().all(|b| b["type"] != "tool_result") => texts(content),
        _ => return None,
    };
    if text.starts_with("<command-message>") {
        return slash_command(&text);
    }
    let written =
        !text.is_empty() && !text.starts_with('<') && !text.starts_with("[Request interrupted");
    written.then_some(text)
}

/// `/name args`, from the tags Claude Code logs a slash command as.
fn slash_command(text: &str) -> Option<String> {
    let tag = |name: &str| {
        let (_, rest) = text.split_once(&format!("<{name}>"))?;
        let (inside, _) = rest.split_once(&format!("</{name}>"))?;
        Some(inside.trim())
    };
    let name = tag("command-name")?.trim_start_matches('/');
    let args = tag("command-args").unwrap_or_default();
    Some(format!("/{name} {args}").trim_end().to_owned())
}

/// The first `max` characters of `text`.
fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/catch_up")
            .join(name)
    }

    fn read_lines(lines: &[&str]) -> CatchUp {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("t.jsonl");
        fs::write(&path, lines.join("\n")).unwrap();
        read(&path).unwrap()
    }

    #[test]
    fn claude_covers_only_the_latest_prompt() {
        let got = read(&fixture("claude.jsonl")).unwrap();
        assert_eq!(
            got,
            CatchUp {
                prompt: Some("add a retry to the fetcher".into()),
                message: Some("Added the retry.".into()),
                commands: 1,
                files: vec!["/repo/src/a.rs".into(), "/repo/n.ipynb".into()],
                total_files: 2,
            }
        );
    }

    #[test]
    fn codex_covers_only_the_latest_prompt() {
        let got = read(&fixture("codex.jsonl")).unwrap();
        assert_eq!(
            got,
            CatchUp {
                prompt: Some("rename the flag".into()),
                message: Some("Renamed it.".into()),
                commands: 1,
                files: vec!["/repo/src/cli.rs".into()],
                total_files: 1,
            }
        );
    }

    #[test]
    fn a_slash_command_is_shown_as_typed() {
        let got = read_lines(&[
            r#"{"type":"user","message":{"content":"<command-message>plan</command-message>\n<command-name>/plan</command-name>\n<command-args>a cache</command-args>"}}"#,
        ]);
        assert_eq!(got.prompt.as_deref(), Some("/plan a cache"));
    }

    #[test]
    fn a_cut_first_line_is_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("t.jsonl");
        let first = r#"{"type":"user","message":{"content":"first"}}"#;
        let second = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"hi"}]}}"#;
        fs::write(&path, format!("{first}\n{second}\n")).unwrap();
        let tail = second.len() as u64 + 1;

        // Exactly the second line, then a little of the first as well.
        for max in [tail, tail + 5] {
            let got = read_up_to(&path, max).unwrap();
            assert_eq!(got.prompt, None);
            assert_eq!(got.message.as_deref(), Some("hi"));
        }
        let all = read_up_to(&path, tail + first.len() as u64 + 1).unwrap();
        assert_eq!(all.prompt.as_deref(), Some("first"));
    }

    #[test]
    fn long_text_and_many_files_are_capped() {
        let prompt = format!(
            r#"{{"type":"user","message":{{"content":"{}"}}}}"#,
            "é".repeat(MAX_PROMPT + 1)
        );
        let edits: Vec<_> = (0..10)
            .map(|i| {
                format!(
                    r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","name":"Edit","input":{{"file_path":"f{i}"}}}}]}}}}"#
                )
            })
            .collect();
        let mut lines = vec![prompt.as_str()];
        lines.extend(edits.iter().map(String::as_str));
        let got = read_lines(&lines);
        assert_eq!(got.prompt.unwrap().chars().count(), MAX_PROMPT);
        assert_eq!(got.files.len(), MAX_FILES);
        assert_eq!(got.files[0], "f9");
        assert_eq!(got.total_files, 10);
    }

    #[test]
    fn a_directory_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(read(tmp.path()).is_err());
    }
}
