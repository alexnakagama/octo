//! The parts of Claude Code's own settings octo needs: the user's status line,
//! which octo's status line wraps (ADR 0069).

use std::path::{Path, PathBuf};

use serde_json::Value;

/// A `statusLine` of type `command` from a Claude Code settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusLine {
    pub command: String,
    pub padding: Option<u64>,
    /// Seconds between runs on top of Claude Code's own updates.
    pub refresh_interval: Option<u64>,
}

/// Claude Code's config folder: `$CLAUDE_CONFIG_DIR`, else `~/.claude`.
pub fn config_dir() -> Option<PathBuf> {
    match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir)),
        None => std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".claude")),
    }
}

/// The status line in the user's own settings.
pub fn user_status_line() -> Option<StatusLine> {
    read(&config_dir()?.join("settings.json"))
}

/// The status line Claude Code would run in `project` without octo's: the
/// first set in the project's local settings, its shared settings, then the
/// user's settings in `config_dir`.
pub fn find_status_line(project: Option<&Path>, config_dir: Option<&Path>) -> Option<StatusLine> {
    let mut files = Vec::new();
    if let Some(project) = project {
        let dir = project.join(".claude");
        files.push(dir.join("settings.local.json"));
        files.push(dir.join("settings.json"));
    }
    if let Some(dir) = config_dir {
        files.push(dir.join("settings.json"));
    }
    files.iter().find_map(|file| read(file))
}

/// The status line set in one settings file, if it is a command.
fn read(file: &Path) -> Option<StatusLine> {
    let text = std::fs::read_to_string(file).ok()?;
    parse(&serde_json::from_str(&text).ok()?)
}

fn parse(settings: &Value) -> Option<StatusLine> {
    let line = settings.get("statusLine")?;
    if line.get("type").and_then(Value::as_str) != Some("command") {
        return None;
    }
    let command = line.get("command")?.as_str()?.trim();
    if command.is_empty() {
        return None;
    }
    Some(StatusLine {
        command: command.to_owned(),
        padding: line.get("padding").and_then(Value::as_u64),
        refresh_interval: line.get("refreshInterval").and_then(Value::as_u64),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn parses_a_command_status_line() {
        let settings = serde_json::json!({"statusLine": {
            "type": "command", "command": " bash ~/s.sh ", "padding": 0, "refreshInterval": 30
        }});
        assert_eq!(
            parse(&settings),
            Some(StatusLine {
                command: "bash ~/s.sh".into(),
                padding: Some(0),
                refresh_interval: Some(30),
            })
        );
    }

    #[test]
    fn ignores_what_is_not_a_command() {
        for settings in [
            serde_json::json!({}),
            serde_json::json!({"statusLine": {"type": "static", "command": "x"}}),
            serde_json::json!({"statusLine": {"type": "command", "command": "  "}}),
            serde_json::json!({"statusLine": {"type": "command"}}),
            serde_json::json!({"statusLine": "x"}),
        ] {
            assert_eq!(parse(&settings), None, "{settings}");
        }
    }

    #[test]
    fn local_then_project_then_user_settings() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("p");
        let config = dir.path().join("c");
        let line =
            |cmd: &str| format!(r#"{{"statusLine":{{"type":"command","command":"{cmd}"}}}}"#);
        let found = || find_status_line(Some(&project), Some(&config)).map(|s| s.command);

        assert_eq!(found(), None);
        write(&config.join("settings.json"), &line("user"));
        assert_eq!(found().as_deref(), Some("user"));
        write(&project.join(".claude/settings.json"), &line("project"));
        assert_eq!(found().as_deref(), Some("project"));
        write(&project.join(".claude/settings.local.json"), &line("local"));
        assert_eq!(found().as_deref(), Some("local"));
        // A broken file is skipped.
        write(&project.join(".claude/settings.local.json"), "{");
        assert_eq!(found().as_deref(), Some("project"));
        assert_eq!(
            find_status_line(None, Some(&config)).unwrap().command,
            "user"
        );
    }
}
