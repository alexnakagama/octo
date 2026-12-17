//! Token usage read from an agent's own transcript (Claude Code's session
//! log or a Codex rollout).

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use octo_protocol::TokenUsage;
use serde::Deserialize;

/// Most bytes read by one poll; the rest waits for the next one.
const MAX_POLL_BYTES: u64 = 8 * 1024 * 1024;

/// Claude's standard and long context windows. The transcript doesn't state
/// the window, so unless Claude Code has reported it through octo's status
/// line (ADR 0069) it is guessed from the reply's model; for a model not known
/// to be long, the long one is assumed once the context has outgrown the other.
const CLAUDE_WINDOW: u64 = 200_000;
const CLAUDE_LONG_WINDOW: u64 = 1_000_000;

/// Models whose window is long without opting in. Matched anywhere in the id,
/// which can carry a provider prefix or a date. The 4.6 models are left out:
/// Claude Code gives them the long window only as `[1m]`, which isn't logged.
const CLAUDE_LONG_MODELS: &[&str] = &[
    "claude-fable-5",
    "claude-mythos-5",
    "claude-mythos-preview",
    "claude-opus-5",
    "claude-opus-4-8",
    "claude-opus-4-7",
    "claude-sonnet-5",
    "claude-haiku-5-5",
];

/// Follows one pane's transcript, reading only what was appended since the
/// last poll.
#[derive(Debug, Default)]
pub struct UsageReader {
    path: PathBuf,
    offset: u64,
    /// Ids of the Claude replies already counted.
    seen: HashSet<String>,
    totals: TokenUsage,
    /// Whether a Claude context has been seen past the standard window.
    outgrown: bool,
    /// What the last poll that found a change returned.
    last: Option<TokenUsage>,
    /// The Claude context window Claude Code reported, which beats the guess.
    /// It belongs to the agent, not the transcript, so it survives a reset.
    reported: Option<u64>,
    /// How full the context is, as Claude Code last reported it (ADR 0070).
    /// Kept across a reset like `reported`; the next report replaces it.
    used: Option<u8>,
}

impl UsageReader {
    /// The usage so far, or `None` if it hasn't changed since the last call.
    pub fn poll(&mut self, path: &Path) -> io::Result<Option<TokenUsage>> {
        self.poll_up_to(path, MAX_POLL_BYTES)
    }

    fn poll_up_to(&mut self, path: &Path, max: u64) -> io::Result<Option<TokenUsage>> {
        // Checked before opening: opening a FIFO would block.
        let meta = fs::metadata(path)?;
        if !meta.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "transcript is not a regular file",
            ));
        }
        if self.path != path || meta.len() < self.offset {
            self.restart();
            self.path = path.to_owned();
        }
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut chunk = Vec::new();
        file.take(max).read_to_end(&mut chunk)?;
        let end = match chunk.iter().rposition(|&b| b == b'\n') {
            Some(at) => at + 1,
            // A line longer than a whole poll would stall the reader.
            None if chunk.len() as u64 == max => chunk.len(),
            None => return Ok(None),
        };
        self.offset += end as u64;

        let mut found = false;
        for line in chunk[..end].split(|&b| b == b'\n') {
            let Some(line) = std::str::from_utf8(line).ok().and_then(parse_line) else {
                continue;
            };
            match line {
                Line::Claude {
                    id,
                    long,
                    input,
                    cache_read,
                    cache_create,
                    output,
                } => {
                    if !self.seen.insert(id) {
                        continue;
                    }
                    let totals = &mut self.totals;
                    totals.context = input + cache_read + cache_create + output;
                    totals.input += input + cache_create;
                    totals.output += output;
                    self.outgrown |= totals.context > CLAUDE_WINDOW;
                    totals.window = Some(self.reported.unwrap_or(if long || self.outgrown {
                        CLAUDE_LONG_WINDOW
                    } else {
                        CLAUDE_WINDOW
                    }));
                    totals.used_percent = self.used;
                }
                Line::Codex(usage) => self.totals = usage,
            }
            found = true;
        }
        if !found || self.last.as_ref() == Some(&self.totals) {
            return Ok(None);
        }
        self.last = Some(self.totals.clone());
        Ok(self.last.clone())
    }
}

impl UsageReader {
    /// Forgets the transcript, as for a new conversation, but keeps the
    /// reported window.
    pub fn restart(&mut self) {
        *self = UsageReader {
            reported: self.reported,
            used: self.used,
            ..UsageReader::default()
        };
    }

    /// Takes what Claude Code reported about its context: the window's size
    /// (`None` or 0 keeps the known one) and how full it is (`None` clears
    /// it). Returns the usage with them, if any has been read and it changed.
    pub fn set_reported(&mut self, window: Option<u64>, used: Option<u8>) -> Option<TokenUsage> {
        if let Some(window) = window.filter(|&w| w > 0) {
            self.reported = Some(window);
        }
        self.used = used;
        let last = self.last.as_mut()?;
        let window = self.reported.or(last.window);
        if last.window == window && last.used_percent == used {
            return None;
        }
        last.window = window;
        last.used_percent = used;
        self.totals.window = window;
        self.totals.used_percent = used;
        Some(last.clone())
    }
}

/// What one transcript line says about usage.
#[derive(Debug, PartialEq, Eq)]
enum Line {
    /// One content block of a reply; every block of a reply repeats its usage.
    Claude {
        id: String,
        /// Whether the reply's model is one of [`CLAUDE_LONG_MODELS`].
        long: bool,
        input: u64,
        cache_read: u64,
        cache_create: u64,
        output: u64,
    },
    /// Codex reports the whole session so far.
    Codex(TokenUsage),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Record {
    Assistant {
        #[serde(default, rename = "isSidechain")]
        sidechain: bool,
        message: ClaudeMessage,
    },
    EventMsg {
        payload: CodexEvent,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct ClaudeMessage {
    id: String,
    #[serde(default)]
    model: String,
    usage: ClaudeUsage,
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct ClaudeUsage {
    input_tokens: u64,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    output_tokens: u64,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum CodexEvent {
    TokenCount {
        info: Option<CodexInfo>,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct CodexInfo {
    total_token_usage: CodexUsage,
    last_token_usage: CodexUsage,
    model_context_window: Option<u64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CodexUsage {
    input_tokens: u64,
    cached_input_tokens: u64,
    output_tokens: u64,
    total_tokens: u64,
}

fn parse_line(s: &str) -> Option<Line> {
    match serde_json::from_str(s).ok()? {
        // A sidechain is a sub-agent with a context of its own.
        Record::Assistant {
            sidechain: false,
            message: ClaudeMessage { id, model, usage },
        } => {
            let cache_read = usage.cache_read_input_tokens.unwrap_or(0);
            let cache_create = usage.cache_creation_input_tokens.unwrap_or(0);
            // Replies Claude Code makes up itself (API errors) report zeros.
            if usage.input_tokens + cache_read + cache_create + usage.output_tokens == 0 {
                return None;
            }
            Some(Line::Claude {
                id,
                long: CLAUDE_LONG_MODELS.iter().any(|m| model.contains(m)),
                input: usage.input_tokens,
                cache_read,
                cache_create,
                output: usage.output_tokens,
            })
        }
        Record::EventMsg {
            payload: CodexEvent::TokenCount { info: Some(info) },
        } => Some(Line::Codex(TokenUsage {
            context: info.last_token_usage.total_tokens,
            window: info.model_context_window,
            input: info
                .total_token_usage
                .input_tokens
                .saturating_sub(info.total_token_usage.cached_input_tokens),
            output: info.total_token_usage.output_tokens,
            used_percent: None,
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::io::Write;

    fn reply(id: &str, input: u64, output: u64) -> String {
        format!(
            r#"{{"type":"assistant","message":{{"id":"{id}","usage":{{"input_tokens":{input},"output_tokens":{output}}}}}}}"#
        ) + "\n"
    }

    fn usage(context: u64, window: u64, input: u64, output: u64) -> Option<TokenUsage> {
        Some(TokenUsage {
            context,
            window: Some(window),
            input,
            output,
            used_percent: None,
        })
    }

    fn append(file: &mut tempfile::NamedTempFile, text: &str) {
        file.write_all(text.as_bytes()).unwrap();
        file.flush().unwrap();
    }

    #[test]
    fn a_half_written_line_waits_for_its_end() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let line = reply("a", 100, 10);
        let (head, tail) = line.split_at(40);
        let mut reader = UsageReader::default();
        append(&mut file, head);
        assert_eq!(reader.poll(file.path()).unwrap(), None);
        append(&mut file, tail);
        assert_eq!(
            reader.poll(file.path()).unwrap(),
            usage(110, 200_000, 100, 10)
        );
        assert_eq!(reader.poll(file.path()).unwrap(), None);
    }

    #[test]
    fn duplicate_ids_count_once_across_polls() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut reader = UsageReader::default();
        append(&mut file, &reply("a", 100, 10));
        reader.poll(file.path()).unwrap();
        append(&mut file, &reply("a", 100, 10));
        assert_eq!(reader.poll(file.path()).unwrap(), None);
        append(&mut file, &reply("b", 200, 20));
        assert_eq!(
            reader.poll(file.path()).unwrap(),
            usage(220, 200_000, 300, 30)
        );
    }

    #[test]
    fn the_claude_window_grows_and_stays_grown() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut reader = UsageReader::default();
        append(&mut file, &reply("a", 250_000, 10));
        assert_eq!(
            reader.poll(file.path()).unwrap(),
            usage(250_010, 1_000_000, 250_000, 10)
        );
        append(&mut file, &reply("b", 90, 10));
        assert_eq!(
            reader.poll(file.path()).unwrap(),
            usage(100, 1_000_000, 250_090, 20)
        );
    }

    #[test]
    fn the_claude_window_follows_the_model_of_the_last_reply() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut reader = UsageReader::default();
        let mut window = |id: &str, model: &str| {
            let line = reply(id, 39_000, 10)
                .replace(r#""usage""#, &format!(r#""model":"{model}","usage""#));
            append(&mut file, &line);
            reader.poll(file.path()).unwrap().unwrap().window
        };
        assert_eq!(window("a", "claude-sonnet-5-5"), Some(1_000_000));
        assert_eq!(window("b", "claude-haiku-4-5-20251001"), Some(200_000));
        assert_eq!(window("c", "claude-opus-5-5"), Some(1_000_000));
        assert_eq!(window("d", "claude-sonnet-4-6"), Some(200_000));
        assert_eq!(window("e", "claude-haiku-5-5"), Some(1_000_000));
        assert_eq!(window("f", "some-future-model"), Some(200_000));
        assert_eq!(
            window("g", "global.anthropic.claude-fable-5-2"),
            Some(1_000_000)
        );
    }

    #[test]
    fn a_reported_window_beats_the_guess_and_survives_a_restart() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut reader = UsageReader::default();
        // Before anything is read there is no usage to update.
        assert_eq!(reader.set_reported(Some(400_000), None), None);
        let opus = |id: &str| {
            reply(id, 100, 10).replace(r#""usage""#, r#""model":"claude-opus-5-5","usage""#)
        };
        append(&mut file, &opus("a"));
        assert_eq!(
            reader.poll(file.path()).unwrap(),
            usage(110, 400_000, 100, 10)
        );
        // A change is returned once; the same window again is nothing new.
        assert_eq!(
            reader.set_reported(Some(500_000), None),
            usage(110, 500_000, 100, 10)
        );
        assert_eq!(reader.set_reported(Some(500_000), None), None);
        append(&mut file, &opus("b"));
        assert_eq!(
            reader.poll(file.path()).unwrap().unwrap().window,
            Some(500_000)
        );

        reader.restart();
        let mut other = tempfile::NamedTempFile::new().unwrap();
        append(&mut other, &opus("c"));
        assert_eq!(
            reader.poll(other.path()).unwrap(),
            usage(110, 500_000, 100, 10)
        );
    }

    #[test]
    fn a_reported_percentage_is_kept_until_the_next_report() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut reader = UsageReader::default();
        let used = |u: Option<TokenUsage>| u.and_then(|u| u.used_percent);
        // Reported before anything is read: kept for the first poll.
        assert_eq!(reader.set_reported(Some(1_000_000), Some(15)), None);
        append(&mut file, &reply("a", 100, 10));
        assert_eq!(used(reader.poll(file.path()).unwrap()), Some(15));
        // A new percentage is a change; a missing size keeps the known one.
        let next = reader.set_reported(None, Some(16)).unwrap();
        assert_eq!(
            (next.window, next.used_percent),
            (Some(1_000_000), Some(16))
        );
        assert_eq!(reader.set_reported(None, Some(16)), None);
        // More replies keep it, and so does a new conversation.
        append(&mut file, &reply("b", 200, 20));
        assert_eq!(used(reader.poll(file.path()).unwrap()), Some(16));
        reader.restart();
        append(&mut file, &reply("c", 300, 30));
        assert_eq!(used(reader.poll(file.path()).unwrap()), Some(16));
        // A report without one clears it.
        assert_eq!(used(reader.set_reported(Some(1_000_000), None)), None);
        append(&mut file, &reply("d", 400, 40));
        assert_eq!(used(reader.poll(file.path()).unwrap()), None);
    }

    #[test]
    fn truncation_and_another_path_start_over() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut reader = UsageReader::default();
        append(&mut file, &(reply("a", 100, 10) + &reply("b", 200, 20)));
        reader.poll(file.path()).unwrap();
        std::fs::write(file.path(), reply("a", 5, 1)).unwrap();
        assert_eq!(reader.poll(file.path()).unwrap(), usage(6, 200_000, 5, 1));
        let mut other = tempfile::NamedTempFile::new().unwrap();
        append(&mut other, &reply("a", 7, 2));
        assert_eq!(reader.poll(other.path()).unwrap(), usage(9, 200_000, 7, 2));
    }

    #[test]
    fn a_poll_is_capped_and_an_oversized_line_is_skipped() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut reader = UsageReader::default();
        let line = reply("a", 100, 10);
        let cap = line.len() as u64;
        append(&mut file, &format!("{}\n{line}", "x".repeat(line.len())));
        assert_eq!(reader.poll_up_to(file.path(), cap).unwrap(), None);
        assert_eq!(reader.offset, cap);
        assert_eq!(reader.poll_up_to(file.path(), cap).unwrap(), None);
        assert_eq!(
            reader.poll_up_to(file.path(), cap).unwrap(),
            usage(110, 200_000, 100, 10)
        );
    }

    #[test]
    fn codex_last_count_wins() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        append(
            &mut file,
            include_str!("../tests/fixtures/usage/codex.jsonl"),
        );
        let mut reader = UsageReader::default();
        assert_eq!(
            reader.poll(file.path()).unwrap(),
            usage(12504, 258_400, 3500, 140)
        );
    }

    fn parse(fixture: &str) -> Vec<Line> {
        fixture.lines().filter_map(parse_line).collect()
    }

    #[test]
    fn parses_claude_replies_and_skips_the_rest() {
        let reply = |id: &str, cache_read, cache_create, output| Line::Claude {
            id: id.into(),
            long: true,
            input: 2,
            cache_read,
            cache_create,
            output,
        };
        assert_eq!(
            parse(include_str!("../tests/fixtures/usage/claude.jsonl")),
            [
                reply("msg_1", 19900, 18408, 77),
                reply("msg_1", 19900, 18408, 77),
                reply("msg_2", 38308, 432, 285),
            ]
        );
    }

    #[test]
    fn parses_codex_counts_without_cached_input() {
        let count = |context, input, output| {
            Line::Codex(TokenUsage {
                context,
                window: Some(258_400),
                input,
                output,
                used_percent: None,
            })
        };
        assert_eq!(
            parse(include_str!("../tests/fixtures/usage/codex.jsonl")),
            [count(11136, 1779, 13), count(12504, 3500, 140)]
        );
    }
}
