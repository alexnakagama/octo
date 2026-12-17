//! Agent profiles (ADR 0003): what to run for a named agent.
//!
//! The engine takes the list from its config: the built-ins, plus whatever
//! the caller merged into them.

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::claude_settings::StatusLine;

/// Claude Code events that octo listens to for pane state.
const CLAUDE_EVENTS: [&str; 7] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "Notification",
    "Stop",
    "SubagentStop",
];

/// Turns on Claude Code's todo tools, which it may leave off. Their calls are
/// what todo progress is read from (ADR 0042).
const CLAUDE_TODO_ENV: &str = "CLAUDE_CODE_ENABLE_TODO_TOOLS";

/// Codex events that octo listens to, each with the name Codex gives it in its
/// hook trust state and the timeout in seconds Codex fills in for it.
const CODEX_EVENTS: [(&str, &str, u32); 9] = [
    ("SessionStart", "session_start", 600),
    ("UserPromptSubmit", "user_prompt_submit", 600),
    ("PreToolUse", "pre_tool_use", 600),
    ("PermissionRequest", "permission_request", 600),
    ("PostToolUse", "post_tool_use", 600),
    ("Interrupt", "interrupt", 1),
    ("Stop", "stop", 600),
    ("SubagentStart", "subagent_start", 600),
    ("SubagentStop", "subagent_stop", 600),
];

/// Which kind of state hooks octo can inject into an agent's command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentHooks {
    None,
    Claude,
    Codex,
}

/// How an initial prompt reaches the agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PromptMode {
    /// Appended to the command line as `-- <prompt>`.
    Argument,
    /// Written to the PTY, then Enter, right after start.
    #[default]
    Typed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProfile {
    pub name: String,
    pub command: Vec<String>,
    pub hooks: AgentHooks,
    /// Extra environment for the agent. A spawn request's own env wins.
    pub env: Vec<(String, String)>,
    pub prompt: PromptMode,
}

fn profile(name: &str, command: &[&str], hooks: AgentHooks) -> AgentProfile {
    AgentProfile {
        name: name.to_owned(),
        command: command.iter().map(|s| (*s).to_owned()).collect(),
        hooks,
        env: Vec::new(),
        prompt: PromptMode::Typed,
    }
}

/// Extra arguments that deliver `prompt` on the command line. Empty for
/// `Typed`, which the engine writes to the PTY instead.
pub fn prompt_args(mode: PromptMode, prompt: &str) -> Vec<String> {
    match mode {
        PromptMode::Argument => vec!["--".to_owned(), prompt.to_owned()],
        PromptMode::Typed => Vec::new(),
    }
}

/// The built-in profiles, in menu order.
pub fn builtin() -> Vec<AgentProfile> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_owned());
    let mut claude = profile("claude", &["claude"], AgentHooks::Claude);
    claude.prompt = PromptMode::Argument;
    let mut codex = profile("codex", &["codex"], AgentHooks::Codex);
    codex.prompt = PromptMode::Argument;
    vec![
        claude,
        codex,
        profile("shell", &[shell.as_str()], AgentHooks::None),
    ]
}

/// Adds `extra` to `base`. A profile with a known name replaces that entry in
/// place; new names go to the end.
pub fn merge(mut base: Vec<AgentProfile>, extra: Vec<AgentProfile>) -> Vec<AgentProfile> {
    for profile in extra {
        match base.iter_mut().find(|p| p.name == profile.name) {
            Some(slot) => *slot = profile,
            None => base.push(profile),
        }
    }
    base
}

pub fn resolve(profiles: &[AgentProfile], name: &str) -> Option<AgentProfile> {
    profiles.iter().find(|p| p.name == name).cloned()
}

/// Extra arguments that make an agent report its state through `octo hook`,
/// and for Claude Code also offer the todo tools those reports cover and run
/// `octo statusline`, which reports the context window (ADR 0069). `octo` is
/// the executable the hooks call. `user_line` is the user's own status line,
/// whose padding and refresh interval octo's keeps; it runs the command itself.
pub fn hook_args(hooks: AgentHooks, octo: &Path, user_line: Option<&StatusLine>) -> Vec<String> {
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
            let settings = format!(
                r#"{{"env":{{"{CLAUDE_TODO_ENV}":"1"}},"hooks":{{{}}},"statusLine":{}}}"#,
                events.join(","),
                status_line(&octo, user_line)
            );
            vec!["--settings".to_owned(), settings]
        }
        AgentHooks::Codex => {
            // Codex runs `notify` without a shell, and appends its JSON payload
            // as one more argument. The value is a TOML array; a JSON string
            // literal is also a valid TOML basic string.
            let exe = json_str(&octo.to_string_lossy());
            let notify = format!(r#"notify=[{exe},"hook","agent-turn-complete"]"#);
            let mut args = vec!["-c".to_owned(), notify];
            args.extend(codex_hook_args(octo));
            args
        }
    }
}

/// The `statusLine` setting that runs `octo statusline`, with the user's
/// padding and refresh interval. `octo` is already shell-quoted.
fn status_line(octo: &str, user_line: Option<&StatusLine>) -> String {
    let mut line = serde_json::json!({
        "type": "command",
        "command": format!("{octo} statusline"),
    });
    if let Some(user) = user_line {
        if let Some(padding) = user.padding {
            line["padding"] = padding.into();
        }
        if let Some(every) = user.refresh_interval {
            line["refreshInterval"] = every.into();
        }
    }
    line.to_string()
}

/// The overrides that turn on Codex's hooks for one run. Codex asks the user to
/// review a hook it doesn't trust, so the trust goes on the command line too and
/// their config is left alone.
fn codex_hook_args(octo: &Path) -> Vec<String> {
    let octo = shell_quote(&octo.to_string_lossy());
    let mut args = Vec::new();
    let mut trust = Vec::new();
    for (event, label, timeout) in CODEX_EVENTS {
        let command = format!("{octo} hook {event}");
        let quoted = json_str(&command);
        args.push("-c".to_owned());
        args.push(format!(
            r#"hooks.{event}=[{{hooks=[{{type="command",command={quoted}}}]}}]"#
        ));
        // The key Codex gives the first hook of an event set on the command line.
        let hash = codex_hook_hash(label, &command, timeout);
        trust.push(format!(
            r#""/<session-flags>/config.toml:{label}:0:0"={{trusted_hash="{hash}"}}"#
        ));
    }
    args.push("-c".to_owned());
    args.push(format!("hooks.state={{{}}}", trust.join(",")));
    args
}

/// The hash Codex trusts a command hook by: SHA-256 of its definition as compact
/// JSON with sorted keys, defaults filled in. Codex doesn't document it.
fn codex_hook_hash(label: &str, command: &str, timeout: u32) -> String {
    let definition = serde_json::json!({
        "event_name": label,
        "hooks": [{"async": false, "command": command, "timeout": timeout, "type": "command"}],
    });
    format!("sha256:{:x}", Sha256::digest(definition.to_string()))
}

/// Extra arguments that make an agent take up its conversation `session`
/// again. Empty for agents octo can't resume.
pub fn resume_args(hooks: AgentHooks, session: &str) -> Vec<String> {
    match hooks {
        AgentHooks::None => Vec::new(),
        AgentHooks::Claude => vec!["--resume".to_owned(), session.to_owned()],
        AgentHooks::Codex => vec!["resume".to_owned(), session.to_owned()],
    }
}

/// Whether `command` already says which conversation to continue.
pub fn picks_own_session(hooks: AgentHooks, command: &[String]) -> bool {
    let picks = |arg: &str| match hooks {
        AgentHooks::None => false,
        AgentHooks::Claude => matches!(arg, "--resume" | "-r" | "--continue" | "-c"),
        // For Codex `-c` is a config override.
        AgentHooks::Codex => matches!(arg, "resume" | "--last"),
    };
    command.iter().any(|arg| picks(arg))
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
    fn profile_merge_replaces_in_place_and_appends_new_names() {
        let base = vec![
            profile("claude", &["claude"], AgentHooks::Claude),
            profile("codex", &["codex"], AgentHooks::None),
        ];
        let extra = vec![
            profile("aider", &["aider"], AgentHooks::None),
            profile("claude", &["claude", "--model", "opus"], AgentHooks::Claude),
        ];
        let merged = merge(base, extra);

        let names: Vec<&str> = merged.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["claude", "codex", "aider"]);
        let claude = resolve(&merged, "claude").unwrap();
        assert_eq!(claude.command, ["claude", "--model", "opus"]);
        assert!(resolve(&merged, "missing").is_none());
    }

    #[test]
    fn profile_without_hooks_gets_no_args() {
        assert!(hook_args(AgentHooks::None, Path::new("/usr/bin/octo"), None).is_empty());
    }

    #[test]
    fn profile_claude_hooks_cover_every_event() {
        let args = hook_args(AgentHooks::Claude, Path::new("/usr/bin/octo"), None);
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
    fn profile_claude_gets_the_todo_tools() {
        let args = hook_args(AgentHooks::Claude, Path::new("/usr/bin/octo"), None);
        let settings: serde_json::Value = serde_json::from_str(&args[1]).unwrap();
        assert_eq!(settings["env"][CLAUDE_TODO_ENV], "1");
    }

    #[test]
    fn profile_claude_runs_octos_status_line_with_the_users_timing() {
        let octo = Path::new("/usr/bin/octo");
        let args = hook_args(AgentHooks::Claude, octo, None);
        let settings: serde_json::Value = serde_json::from_str(&args[1]).unwrap();
        assert_eq!(
            settings["statusLine"],
            serde_json::json!({"type": "command", "command": "'/usr/bin/octo' statusline"})
        );

        let user = StatusLine {
            command: "bash ~/s.sh".into(),
            padding: Some(0),
            refresh_interval: Some(30),
        };
        let args = hook_args(AgentHooks::Claude, octo, Some(&user));
        let settings: serde_json::Value = serde_json::from_str(&args[1]).unwrap();
        assert_eq!(settings["statusLine"]["padding"], 0);
        assert_eq!(settings["statusLine"]["refreshInterval"], 30);
        // The user's command runs inside `octo statusline`, not in its place.
        assert_eq!(
            settings["statusLine"]["command"],
            "'/usr/bin/octo' statusline"
        );
    }

    #[test]
    fn profile_prompt_modes() {
        assert_eq!(prompt_args(PromptMode::Argument, "-x go"), ["--", "-x go"]);
        assert!(prompt_args(PromptMode::Typed, "go").is_empty());
        let modes: Vec<PromptMode> = builtin().iter().map(|p| p.prompt).collect();
        assert_eq!(
            modes,
            [
                PromptMode::Argument,
                PromptMode::Argument,
                PromptMode::Typed
            ]
        );
    }

    #[test]
    fn profile_agents_with_hooks_can_resume() {
        assert_eq!(resume_args(AgentHooks::Claude, "abc"), ["--resume", "abc"]);
        assert_eq!(resume_args(AgentHooks::Codex, "abc"), ["resume", "abc"]);
        assert!(resume_args(AgentHooks::None, "abc").is_empty());
    }

    #[test]
    fn profile_hook_path_survives_shell_and_json_quoting() {
        let path = r#"/tmp/it's a "dir"/octo"#;
        let args = hook_args(AgentHooks::Claude, Path::new(path), None);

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
    fn profile_codex_hook_is_a_notify_override() {
        let args = hook_args(AgentHooks::Codex, Path::new("/usr/bin/octo"), None);
        assert_eq!(
            args[..2],
            [
                "-c",
                r#"notify=["/usr/bin/octo","hook","agent-turn-complete"]"#
            ]
        );
    }

    #[test]
    fn profile_codex_hooks_cover_turn_start() {
        let args = hook_args(AgentHooks::Codex, Path::new("/usr/bin/octo"), None);
        let state = args.last().unwrap();
        for (event, label, timeout) in CODEX_EVENTS {
            let command = format!("'/usr/bin/octo' hook {event}");
            let entry =
                format!(r#"hooks.{event}=[{{hooks=[{{type="command",command="{command}"}}]}}]"#);
            assert!(args.contains(&entry), "{event} missing in {args:?}");
            let trust = format!(
                r#""/<session-flags>/config.toml:{label}:0:0"={{trusted_hash="{}"}}"#,
                codex_hook_hash(label, &command, timeout)
            );
            assert!(state.contains(&trust), "{label} untrusted in {state}");
        }
        assert!(
            args.iter()
                .any(|a| a.starts_with("hooks.UserPromptSubmit="))
        );
    }

    // Codex 0.177.4 accepted hashes made this way; `Interrupt` defaults to 1 s.
    #[test]
    fn profile_codex_hook_hash_is_the_one_codex_computes() {
        assert_eq!(
            codex_hook_hash("stop", "'/usr/bin/octo' hook stop", 600),
            "sha256:148dd17f34a25f25c864ef28a8022c3fb8d14c2a2f65488d1382af8b321a9ddd"
        );
        assert_eq!(
            codex_hook_hash("interrupt", "'/usr/bin/octo' hook interrupt", 1),
            "sha256:fccdf005751381349cee9ac0d4a24e9f616fe824e4937c693c09891d3539179f"
        );
        assert!(CODEX_EVENTS.contains(&("Interrupt", "interrupt", 1)));
        assert_eq!(
            codex_hook_hash("subagent_start", "'/usr/bin/octo' hook subagent_start", 600),
            "sha256:a2e261548f7e3d3a59907cc0feae3d59f5b776df5a3e8d3773771a7021dd3327"
        );
        assert_eq!(
            codex_hook_hash("subagent_stop", "'/usr/bin/octo' hook subagent_stop", 600),
            "sha256:8d81f26f383c58d739b24ff833adab6473e05ce960e6604fcdaa5e0f42cb2f50"
        );
    }

    #[test]
    fn profile_codex_hook_path_survives_toml_quoting() {
        let path = r#"/tmp/it's a "dir\"/octo"#;
        let args = hook_args(AgentHooks::Codex, Path::new(path), None);

        let start = r#"notify=[""#.len();
        let end = args[1].find(r#"","hook""#).unwrap();
        assert_eq!(unescape(&args[1][start..end]), path);
    }

    #[test]
    fn profile_picks_own_session_depends_on_the_agent() {
        let picks = |hooks, args: &[&str]| {
            let command: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
            picks_own_session(hooks, &command)
        };
        for flag in ["--resume", "-r", "--continue", "-c"] {
            assert!(picks(AgentHooks::Claude, &["claude", flag]), "{flag}");
        }
        assert!(picks(AgentHooks::Codex, &["codex", "resume", "abc"]));
        assert!(picks(AgentHooks::Codex, &["codex", "resume", "--last"]));
        assert!(!picks(AgentHooks::Codex, &["codex", "-c", "model=x"]));
        assert!(!picks(AgentHooks::None, &["aider", "--resume"]));
    }

    #[test]
    fn profile_json_str_escapes_control_characters() {
        assert_eq!(json_str("a\nb\\"), r#""a\u000ab\\""#);
    }
}
