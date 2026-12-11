//! Agent profiles (ADR 0003): what to run for a named agent.
//!
//! Built in for now; a TOML config file can extend this list later without
//! changing the engine.

use std::path::Path;

/// Claude Code events that octo listens to for pane state.
const CLAUDE_EVENTS: [&str; 6] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "Notification",
    "Stop",
];

/// Which kind of state hooks octo can inject into an agent's command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentHooks {
    None,
    Claude,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProfile {
    pub name: String,
    pub command: Vec<String>,
    pub hooks: AgentHooks,
}

fn profile(name: &str, command: &[&str], hooks: AgentHooks) -> AgentProfile {
    AgentProfile {
        name: name.to_owned(),
        command: command.iter().map(|s| (*s).to_owned()).collect(),
        hooks,
    }
}

/// The built-in profiles, in menu order.
pub fn builtin() -> Vec<AgentProfile> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_owned());
    vec![
        profile("claude", &["claude"], AgentHooks::Claude),
        profile("codex", &["codex"], AgentHooks::None),
        profile("shell", &[shell.as_str()], AgentHooks::None),
    ]
}

pub fn resolve(name: &str) -> Option<AgentProfile> {
    builtin().into_iter().find(|p| p.name == name)
}

/// Extra arguments that make an agent report its state through `octo hook`.
/// `octo` is the executable the hooks call.
pub fn hook_args(hooks: AgentHooks, octo: &Path) -> Vec<String> {
    match hooks {
        AgentHooks::None => Vec::new(),
        AgentHooks::Claude => {
            let octo = shell_quote(&octo.to_string_lossy());
            let events: Vec<String> = CLAUDE_EVENTS
                .iter()
                .map(|event| {
                    let command = json_str(&format!("{octo} hook {event}"));
                    format!(r#""{event}":[{{"hooks":[{{"type":"command","command":{command}}}]}}]"#)
                })
                .collect();
            let settings = format!(r#"{{"hooks":{{{}}}}}"#, events.join(","));
            vec!["--settings".to_owned(), settings]
        }
    }
}

/// Extra arguments that make an agent take up its conversation `session`
/// again. Empty for agents octo can't resume.
pub fn resume_args(hooks: AgentHooks, session: &str) -> Vec<String> {
    match hooks {
        AgentHooks::None => Vec::new(),
        AgentHooks::Claude => vec!["--resume".to_owned(), session.to_owned()],
    }
}

/// Quotes `s` as a single POSIX shell word.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Encodes `s` as a JSON string literal, including the surrounding quotes.
fn json_str(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str(r#"\""#),
            '\\' => out.push_str(r"\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Undoes `json_str` for the escapes these tests produce.
    fn unescape(s: &str) -> String {
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                out.extend(chars.next());
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn profile_without_hooks_gets_no_args() {
        assert!(hook_args(AgentHooks::None, Path::new("/usr/bin/octo")).is_empty());
    }

    #[test]
    fn profile_claude_hooks_cover_every_event() {
        let args = hook_args(AgentHooks::Claude, Path::new("/usr/bin/octo"));
        assert_eq!(args.len(), 2);
        assert_eq!(args[0], "--settings");
        for event in CLAUDE_EVENTS {
            let entry = format!(
                r#""{event}":[{{"hooks":[{{"type":"command","command":"'/usr/bin/octo' hook {event}"}}]}}]"#
            );
            assert!(args[1].contains(&entry), "{event} missing in {}", args[1]);
        }
    }

    #[test]
    fn profile_only_claude_can_resume() {
        assert_eq!(resume_args(AgentHooks::Claude, "abc"), ["--resume", "abc"]);
        assert!(resume_args(AgentHooks::None, "abc").is_empty());
    }

    #[test]
    fn profile_hook_path_survives_shell_and_json_quoting() {
        let path = r#"/tmp/it's a "dir"/octo"#;
        let args = hook_args(AgentHooks::Claude, Path::new(path));

        let start = args[1].find(r#""command":""#).unwrap() + r#""command":""#.len();
        let end = start + args[1][start..].find(r#" hook SessionStart""#).unwrap();
        let word = unescape(&args[1][start..end]);

        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("printf %s {word}"))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap(), path);
    }

    #[test]
    fn profile_json_str_escapes_control_characters() {
        assert_eq!(json_str("a\nb\\"), r#""a\u000ab\\""#);
    }
}
