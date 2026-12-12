//! The config file: TOML, read once at startup.

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::Path;

use anyhow::{Context, Result, bail};
use octo_core::profile::{AgentHooks, AgentProfile, PromptMode};
use octo_tui::{Prefix, SidebarOrder, Theme};
use serde::Deserialize;

/// What the config file sets. Anything it leaves out keeps its default.
#[derive(Debug)]
pub struct Config {
    pub prefix: Prefix,
    pub notify_cmd: Option<String>,
    pub agent_hooks: Option<bool>,
    /// Capture the mouse for the whole session (default on).
    pub mouse: bool,
    /// How the sidebar orders agents (default creation order).
    pub sidebar_order: SidebarOrder,
    /// Colors of the UI chrome.
    pub theme: Theme,
    /// Profiles to merge into the built-ins.
    pub profiles: Vec<AgentProfile>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            prefix: Prefix::default(),
            notify_cmd: None,
            agent_hooks: None,
            mouse: true,
            sidebar_order: SidebarOrder::default(),
            theme: Theme::default(),
            profiles: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    prefix: Option<String>,
    /// Accepted and ignored: layouts are manual splits now (ADR 0018), and
    /// rejecting the keys would stop octo from starting on existing files.
    #[allow(dead_code)]
    layout: Option<RawLayout>,
    #[allow(dead_code)]
    max_tiles: Option<i64>,
    notify_cmd: Option<String>,
    agent_hooks: Option<bool>,
    mouse: Option<bool>,
    sidebar_order: Option<String>,
    theme: Option<String>,
    #[serde(default, rename = "profile")]
    profiles: Vec<RawProfile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProfile {
    name: String,
    command: Vec<String>,
    #[serde(default)]
    hooks: RawHooks,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    prompt: RawPrompt,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawLayout {
    Tiled,
    Zoomed,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawPrompt {
    Argument,
    #[default]
    Typed,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawHooks {
    #[default]
    None,
    Claude,
}

/// Reads the config file at `path`. A missing file gives the defaults.
pub fn load(path: &Path) -> Result<Config> {
    let context = || format!("config file {}", path.display());
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(e).with_context(context),
    };
    parse(&text).with_context(context)
}

fn parse(text: &str) -> Result<Config> {
    let raw: RawConfig = toml::from_str(text)?;
    let prefix = match raw.prefix {
        Some(s) => Prefix::parse(&s).map_err(anyhow::Error::msg)?,
        None => Prefix::default(),
    };
    let sidebar_order = match raw.sidebar_order.as_deref() {
        None | Some("created") => SidebarOrder::Created,
        Some("attention") => SidebarOrder::Attention,
        Some(other) => {
            bail!("invalid sidebar_order `{other}`: expected \"created\" or \"attention\"")
        }
    };
    let theme = match raw.theme {
        Some(name) => Theme::parse(&name).map_err(anyhow::Error::msg)?,
        None => Theme::default(),
    };
    let mut names = HashSet::new();
    let mut profiles = Vec::with_capacity(raw.profiles.len());
    for p in raw.profiles {
        if p.name.is_empty() {
            bail!("a profile has an empty name");
        }
        if p.command.first().is_none_or(String::is_empty) {
            bail!("profile `{}` has an empty command", p.name);
        }
        if !names.insert(p.name.clone()) {
            bail!("profile `{}` is defined twice", p.name);
        }
        profiles.push(AgentProfile {
            name: p.name,
            command: p.command,
            hooks: match p.hooks {
                RawHooks::None => AgentHooks::None,
                RawHooks::Claude => AgentHooks::Claude,
            },
            env: p.env.into_iter().collect(),
            prompt: match p.prompt {
                RawPrompt::Argument => PromptMode::Argument,
                RawPrompt::Typed => PromptMode::Typed,
            },
        });
    }
    Ok(Config {
        prefix,
        notify_cmd: raw.notify_cmd,
        agent_hooks: raw.agent_hooks,
        mouse: raw.mouse.unwrap_or(true),
        sidebar_order,
        theme,
        profiles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(text: &str) -> String {
        format!("{:#}", parse(text).unwrap_err())
    }

    #[test]
    fn empty_file_gives_the_defaults() {
        let config = parse("").unwrap();
        assert_eq!(config.prefix.to_string(), "Ctrl-B");
        assert_eq!(config.notify_cmd, None);
        assert_eq!(config.agent_hooks, None);
        assert!(config.mouse);
        assert!(config.profiles.is_empty());
    }

    #[test]
    fn every_setting_is_read() {
        let config = parse(
            r#"
            prefix = "C-a"
            notify_cmd = "notify-send"
            agent_hooks = false
            mouse = false
            layout = "zoomed"
            max_tiles = 6

            [[profile]]
            name = "claude"
            command = ["claude", "--model", "opus"]
            hooks = "claude"
            env = { FOO = "bar" }
            prompt = "argument"

            [[profile]]
            name = "aider"
            command = ["aider"]
            "#,
        )
        .unwrap();
        assert_eq!(config.prefix.to_string(), "Ctrl-A");
        assert_eq!(config.notify_cmd.as_deref(), Some("notify-send"));
        assert_eq!(config.agent_hooks, Some(false));
        assert!(!config.mouse);
        let [claude, aider] = config.profiles.as_slice() else {
            panic!("{:?}", config.profiles);
        };
        assert_eq!(claude.command, ["claude", "--model", "opus"]);
        assert_eq!(claude.hooks, AgentHooks::Claude);
        assert_eq!(claude.env, [("FOO".to_owned(), "bar".to_owned())]);
        assert_eq!(claude.prompt, PromptMode::Argument);
        assert_eq!(aider.prompt, PromptMode::Typed);
        assert_eq!(aider.hooks, AgentHooks::None);
        assert!(aider.env.is_empty());
    }

    #[test]
    fn parses_sidebar_order() {
        assert_eq!(parse("").unwrap().sidebar_order, SidebarOrder::Created);
        let created = parse("sidebar_order = \"created\"").unwrap();
        assert_eq!(created.sidebar_order, SidebarOrder::Created);
        let attention = parse("sidebar_order = \"attention\"").unwrap();
        assert_eq!(attention.sidebar_order, SidebarOrder::Attention);
    }

    #[test]
    fn rejects_bad_sidebar_order() {
        let e = error("sidebar_order = \"alpha\"");
        assert!(e.contains("alpha") && e.contains("attention"), "{e}");
    }

    #[test]
    fn parses_theme() {
        assert_eq!(parse("").unwrap().theme, Theme::default());
        let config = parse("theme = \"tokyo-night\"").unwrap();
        assert_eq!(config.theme, Theme::parse("tokyo-night").unwrap());
    }

    #[test]
    fn rejects_unknown_theme() {
        let e = error("theme = \"solarized\"");
        assert!(e.contains("solarized") && e.contains("tokyo-night"), "{e}");
    }

    #[test]
    fn retired_layout_keys_are_accepted_and_ignored() {
        parse("layout = \"zoomed\"\nmax_tiles = 6").unwrap();
        parse("layout = \"tiled\"\nmax_tiles = 0").unwrap();
    }

    #[test]
    fn unknown_keys_and_values_are_rejected() {
        assert!(error("prefx = \"C-a\"").contains("prefx"));
        let profile = "[[profile]]\nname = \"a\"\ncommand = [\"a\"]\n";
        assert!(error(&format!("{profile}cwd = \"/\"")).contains("cwd"));
        assert!(error(&format!("{profile}hooks = \"codex\"")).contains("codex"));
        assert!(error("layout = \"grid\"").contains("grid"));
        assert!(error(&format!("{profile}prompt = \"pasted\"")).contains("pasted"));
    }

    #[test]
    fn bad_prefix_is_rejected() {
        assert!(error("prefix = \"M-a\"").contains("invalid prefix"));
    }

    #[test]
    fn profiles_need_a_name_and_a_command() {
        assert!(error("[[profile]]\nname = \"\"\ncommand = [\"a\"]").contains("empty name"));
        for command in ["[]", "[\"\"]"] {
            let text = format!("[[profile]]\nname = \"a\"\ncommand = {command}");
            assert!(error(&text).contains("empty command"), "{command}");
        }
    }

    #[test]
    fn duplicate_profile_names_are_rejected() {
        let profile = "[[profile]]\nname = \"a\"\ncommand = [\"a\"]\n";
        assert!(error(&profile.repeat(2)).contains("defined twice"));
    }

    #[test]
    fn load_defaults_when_missing_and_names_the_path_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert!(load(&path).unwrap().profiles.is_empty());

        std::fs::write(&path, "prefix = ").unwrap();
        let message = format!("{:#}", load(&path).unwrap_err());
        assert!(message.contains(&path.display().to_string()), "{message}");
    }
}
