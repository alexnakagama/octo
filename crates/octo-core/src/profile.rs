//! Agent profiles (ADR 0003): what to run for a named agent.
//!
//! Built in for now; a TOML config file can extend this list later without
//! changing the engine.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProfile {
    pub name: String,
    pub command: Vec<String>,
}

fn profile(name: &str, command: &[&str]) -> AgentProfile {
    AgentProfile {
        name: name.to_owned(),
        command: command.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// The built-in profiles, in menu order.
pub fn builtin() -> Vec<AgentProfile> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_owned());
    vec![
        profile("claude", &["claude"]),
        profile("codex", &["codex"]),
        profile("shell", &[shell.as_str()]),
    ]
}

pub fn resolve(name: &str) -> Option<AgentProfile> {
    builtin().into_iter().find(|p| p.name == name)
}
