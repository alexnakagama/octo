//! The config file: TOML, read at startup. Only `theme` and
//! `sidebar_width` are ever written back.

use std::collections::{BTreeMap, HashSet};
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use octo_core::profile::{AgentHooks, AgentProfile, PromptMode};
use octo_server::WebBind;
use octo_tui::{
    Color, DiffSplit, IconSet, IconStyle, NamedTheme, Prefix, ProfileIcon, SIDEBAR_MAX,
    SIDEBAR_MIN, SIDEBAR_WIDTH, SidebarOrder, Theme,
};
use serde::Deserialize;
use toml_edit::{DocumentMut, Item};

/// What the config file sets. Anything it leaves out keeps its default.
#[derive(Debug)]
pub struct Config {
    pub prefix: Prefix,
    pub notify_cmd: Option<String>,
    pub agent_hooks: Option<bool>,
    /// Capture the mouse for the whole session (default on).
    pub mouse: bool,
    /// Draw the status line with Nerd Font arrows (default off).
    pub nerd_font: bool,
    /// Color the code in diffs by syntax (default on).
    pub diff_highlight: bool,
    /// Whether diffs open with old and new code side by side (default auto).
    pub diff_split: DiffSplit,
    /// Whether a state change makes the agent glow for a moment.
    pub animations: bool,
    /// How the sidebar orders agents (default grouped by state).
    pub sidebar_order: SidebarOrder,
    /// Columns of the full sidebar (default 30).
    pub sidebar_width: u16,
    /// Minutes away after which reattaching shows what happened (default 5);
    /// 0 turns it off.
    pub away_digest_min: u32,
    /// Colors of the UI chrome.
    pub theme: NamedTheme,
    /// The themes of the `[themes]` tables, by name. Presets aren't listed.
    pub themes: Vec<NamedTheme>,
    /// The icons drawn next to agent names.
    pub icons: IconSet,
    /// Profiles to merge into the built-ins.
    pub profiles: Vec<AgentProfile>,
    /// Files that don't count as overlapping, instead of the default list.
    pub overlap_ignore: Option<Vec<String>>,
    /// Let the daemon look for a newer release once an hour (default on).
    pub update_check: bool,
    /// The phone view, from the `[web]` section.
    pub web: Web,
    /// Push notifications, from the `[push]` section. None pushes nothing.
    pub push: Option<Push>,
    /// Keeping the computer awake, from the `[awake]` section (default on).
    /// None leaves sleep alone.
    pub awake: Option<Awake>,
}

/// How the daemon keeps the computer awake while agents work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Awake {
    /// How long a waiting agent still keeps it awake (default 30 minutes).
    pub grace: Duration,
}

impl Default for Awake {
    fn default() -> Self {
        Awake {
            grace: Duration::from_secs(30 * 60),
        }
    }
}

/// Where the daemon pushes that an agent is waiting, and after how long.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    pub url: String,
    pub token: Option<String>,
    pub delay: Duration,
    /// Adds answer buttons to the notification. Default off.
    pub actions: bool,
}

/// Where the daemon serves the phone view, and whether it does from the start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Web {
    /// Default off.
    pub enabled: bool,
    pub bind: WebBind,
    /// 0 picks a free port.
    pub port: u16,
    /// Lets the page type into agents. Default off.
    pub reply: bool,
    /// Allows replies on a bind the local network can reach. Default off.
    pub allow_lan_reply: bool,
    /// Lets the page start agents; needs `reply` too. Default off.
    pub spawn: bool,
    /// One-tap replies the page offers above the reply box. Empty offers none.
    pub quick_replies: Vec<String>,
}

impl Default for Web {
    fn default() -> Self {
        Web {
            enabled: false,
            bind: WebBind::Ip(Ipv4Addr::UNSPECIFIED.into()),
            port: 7878,
            reply: false,
            allow_lan_reply: false,
            spawn: false,
            quick_replies: ["continue", "yes", "run the tests", "commit"]
                .map(str::to_owned)
                .to_vec(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            prefix: Prefix::default(),
            notify_cmd: None,
            agent_hooks: None,
            mouse: true,
            nerd_font: false,
            diff_highlight: true,
            diff_split: DiffSplit::default(),
            animations: true,
            sidebar_order: SidebarOrder::default(),
            sidebar_width: SIDEBAR_WIDTH,
            away_digest_min: 5,
            theme: default_theme(),
            themes: Vec::new(),
            icons: IconSet::default(),
            profiles: Vec::new(),
            overlap_ignore: None,
            update_check: true,
            web: Web::default(),
            push: None,
            awake: Some(Awake::default()),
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
    nerd_font: Option<bool>,
    diff_highlight: Option<bool>,
    diff_split: Option<String>,
    animations: Option<bool>,
    sidebar_order: Option<String>,
    /// Wider than the value, so that any number gets the range error.
    sidebar_width: Option<i64>,
    away_digest_min: Option<u32>,
    theme: Option<String>,
    #[serde(default)]
    themes: BTreeMap<String, RawTheme>,
    overlap_ignore: Option<Vec<String>>,
    update_check: Option<bool>,
    #[serde(default, rename = "profile")]
    profiles: Vec<RawProfile>,
    icons: Option<String>,
    #[serde(default, rename = "icon")]
    icon: Vec<RawIcon>,
    #[serde(default)]
    web: RawWeb,
    #[serde(default)]
    push: RawPush,
    #[serde(default)]
    awake: RawAwake,
}

/// Serde can't flatten and deny unknown fields at once: every other key is
/// taken as a color, and `Theme::set` rejects the unknown ones.
#[derive(Deserialize)]
struct RawTheme {
    extends: Option<String>,
    #[serde(default)]
    syntax: BTreeMap<String, String>,
    #[serde(flatten)]
    colors: BTreeMap<String, String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAwake {
    enabled: Option<bool>,
    grace_min: Option<u32>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPush {
    url: Option<String>,
    token: Option<String>,
    delay_s: Option<u64>,
    #[serde(default)]
    actions: bool,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWeb {
    enabled: Option<bool>,
    port: Option<u16>,
    bind: Option<String>,
    reply: Option<bool>,
    allow_lan_reply: Option<bool>,
    spawn: Option<bool>,
    quick_replies: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIcon {
    profile: String,
    glyph: String,
    color: Option<String>,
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
    Codex,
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

/// Sets `theme` in the config file at `path`, keeping everything else as
/// written. The file is read again on every call, and left alone on error.
pub fn save_theme(path: &Path, name: &str) -> Result<()> {
    write_key(path, "theme", name.into())
}

/// Sets `sidebar_width`, like [`save_theme`].
pub fn save_sidebar_width(path: &Path, width: u16) -> Result<()> {
    write_key(path, "sidebar_width", i64::from(width).into())
}

fn write_key(path: &Path, key: &str, value: toml_edit::Value) -> Result<()> {
    try_write_key(path, key, value).with_context(|| format!("config file {}", path.display()))
}

fn try_write_key(path: &Path, key: &str, value: toml_edit::Value) -> Result<()> {
    // Renaming over a symlink would replace the link, so write to what it
    // points at. A dangling link is an error.
    let (target, text, permissions) = match std::fs::canonicalize(path) {
        Ok(target) => {
            let text = std::fs::read_to_string(&target)?;
            let permissions = std::fs::metadata(&target)?.permissions();
            (target, text, Some(permissions))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            (path.to_owned(), String::new(), None)
        }
        Err(e) => return Err(e.into()),
    };
    let text = with_key(&text, key, value)?;
    parse(&text)?;
    replace(&target, &text, permissions)?;
    Ok(())
}

fn with_key(text: &str, key: &str, mut value: toml_edit::Value) -> Result<String> {
    let mut doc: DocumentMut = text.parse()?;
    match doc.get(key) {
        // The decor holds the comment after the value.
        Some(Item::Value(old)) => *value.decor_mut() = old.decor().clone(),
        Some(_) => bail!("`{key}` is a table"),
        None => {}
    }
    doc[key] = Item::Value(value);
    Ok(doc.to_string())
}

/// Replaces the file at `path` atomically, creating its directory.
fn replace(path: &Path, text: &str, permissions: Option<std::fs::Permissions>) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let write = || {
        let mut file = std::fs::File::create(&tmp)?;
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        file.write_all(text.as_bytes())?;
        // So a crash can't leave an empty file behind the rename.
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn parse(text: &str) -> Result<Config> {
    let raw: RawConfig = toml::from_str(text)?;
    let prefix = match raw.prefix {
        Some(s) => Prefix::parse(&s).map_err(anyhow::Error::msg)?,
        None => Prefix::default(),
    };
    let sidebar_order = match raw.sidebar_order.as_deref() {
        None => SidebarOrder::default(),
        Some("created") => SidebarOrder::Created,
        Some("attention") => SidebarOrder::Attention,
        Some(other) => {
            bail!("invalid sidebar_order `{other}`: expected \"created\" or \"attention\"")
        }
    };
    let sidebar_width = match raw.sidebar_width {
        None => SIDEBAR_WIDTH,
        Some(n) => match u16::try_from(n) {
            Ok(width) if (SIDEBAR_MIN..=SIDEBAR_MAX).contains(&width) => width,
            _ => bail!("invalid sidebar_width {n}: expected {SIDEBAR_MIN} to {SIDEBAR_MAX}"),
        },
    };
    let diff_split = match raw.diff_split.as_deref() {
        None | Some("auto") => DiffSplit::Auto,
        Some("on") => DiffSplit::On,
        Some("off") => DiffSplit::Off,
        Some(other) => {
            bail!("invalid diff_split `{other}`: expected \"auto\", \"on\" or \"off\"")
        }
    };
    let themes = parse_themes(raw.themes)?;
    let theme = match raw.theme {
        Some(name) => find_theme(name, &themes)?,
        None => default_theme(),
    };
    if raw.overlap_ignore.iter().flatten().any(String::is_empty) {
        bail!("overlap_ignore has an empty entry");
    }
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
                RawHooks::Codex => AgentHooks::Codex,
            },
            env: p.env.into_iter().collect(),
            prompt: match p.prompt {
                RawPrompt::Argument => PromptMode::Argument,
                RawPrompt::Typed => PromptMode::Typed,
            },
        });
    }
    let icons = parse_icons(raw.icons.as_deref(), raw.icon)?;
    let web = parse_web(raw.web)?;
    let push = parse_push(raw.push)?;
    let awake = parse_awake(raw.awake);
    Ok(Config {
        prefix,
        notify_cmd: raw.notify_cmd,
        agent_hooks: raw.agent_hooks,
        mouse: raw.mouse.unwrap_or(true),
        nerd_font: raw.nerd_font.unwrap_or(false),
        diff_highlight: raw.diff_highlight.unwrap_or(true),
        diff_split,
        animations: raw.animations.unwrap_or(true),
        sidebar_order,
        sidebar_width,
        away_digest_min: raw.away_digest_min.unwrap_or(5),
        theme,
        themes,
        icons,
        profiles,
        overlap_ignore: raw.overlap_ignore,
        update_check: raw.update_check.unwrap_or(true),
        web,
        push,
        awake,
    })
}

fn default_theme() -> NamedTheme {
    NamedTheme {
        name: "default".to_owned(),
        theme: Theme::default(),
    }
}

fn parse_themes(raw: BTreeMap<String, RawTheme>) -> Result<Vec<NamedTheme>> {
    raw.into_iter()
        .map(|(name, raw)| {
            if name.is_empty() {
                bail!("a theme has an empty name");
            }
            if Theme::presets().any(|(preset, _)| preset == name) {
                bail!("theme `{name}` has the name of a preset");
            }
            let theme = parse_theme(raw).with_context(|| format!("theme `{name}`"))?;
            Ok(NamedTheme { name, theme })
        })
        .collect()
}

fn parse_theme(raw: RawTheme) -> Result<Theme> {
    let mut theme = match raw.extends {
        Some(name) => Theme::parse(&name)
            .map_err(anyhow::Error::msg)
            .context("extends")?,
        None => Theme::default(),
    };
    // The UI colors come first: unset syntax colors take the final `text`.
    for (key, value) in raw.colors {
        let color = parse_color(&value).with_context(|| format!("color `{key}`"))?;
        theme.set(&key, color).map_err(anyhow::Error::msg)?;
    }
    for (key, value) in raw.syntax {
        let color = parse_color(&value).with_context(|| format!("syntax color `{key}`"))?;
        theme.set_syntax(&key, color).map_err(anyhow::Error::msg)?;
    }
    Ok(theme)
}

/// The preset or custom theme called `name`.
fn find_theme(name: String, custom: &[NamedTheme]) -> Result<NamedTheme> {
    let found = Theme::parse(&name)
        .ok()
        .or_else(|| custom.iter().find(|t| t.name == name).map(|t| t.theme));
    let Some(theme) = found else {
        let presets = Theme::presets().map(|(preset, _)| preset);
        let names: Vec<&str> = presets
            .chain(custom.iter().map(|t| t.name.as_str()))
            .collect();
        bail!("unknown theme `{name}`; valid themes: {}", names.join(", "));
    };
    Ok(NamedTheme { name, theme })
}

fn parse_awake(raw: RawAwake) -> Option<Awake> {
    let grace = raw.grace_min.map_or(Awake::default().grace, |min| {
        Duration::from_secs(u64::from(min) * 60)
    });
    raw.enabled.unwrap_or(true).then_some(Awake { grace })
}

fn parse_push(raw: RawPush) -> Result<Option<Push>> {
    let Some(url) = raw.url else {
        if raw.token.is_some() {
            bail!("push has a `token` but no `url`");
        }
        return Ok(None);
    };
    if !url.starts_with("http://") && !url.starts_with("https://") {
        // The topic is the secret, so the value stays out of the message.
        bail!("invalid push url: expected it to start with http:// or https://");
    }
    Ok(Some(Push {
        url,
        token: raw.token,
        delay: Duration::from_secs(raw.delay_s.unwrap_or(30)),
        actions: raw.actions,
    }))
}

fn parse_web(raw: RawWeb) -> Result<Web> {
    let default = Web::default();
    let bind = match raw.bind {
        Some(text) if text.eq_ignore_ascii_case("tailscale") => WebBind::Tailscale,
        Some(text) => WebBind::Ip(text.parse().with_context(|| {
            format!("invalid web bind `{text}`: expected an IP address or `tailscale`")
        })?),
        None => default.bind,
    };
    Ok(Web {
        enabled: raw.enabled.unwrap_or(default.enabled),
        bind,
        port: raw.port.unwrap_or(default.port),
        reply: raw.reply.unwrap_or(default.reply),
        allow_lan_reply: raw.allow_lan_reply.unwrap_or(default.allow_lan_reply),
        spawn: raw.spawn.unwrap_or(default.spawn),
        quick_replies: match raw.quick_replies {
            Some(replies) => parse_quick_replies(replies)?,
            None => default.quick_replies,
        },
    })
}

fn parse_quick_replies(replies: Vec<String>) -> Result<Vec<String>> {
    if replies.len() > 8 {
        bail!("web quick_replies has {} entries: at most 8", replies.len());
    }
    replies
        .into_iter()
        .map(|reply| {
            if reply.chars().any(char::is_control) {
                bail!("web quick_replies has an entry with a control character");
            }
            let reply = reply.trim();
            if reply.is_empty() {
                bail!("web quick_replies has an empty entry");
            }
            if reply.chars().count() > 40 {
                bail!("web quick_replies entry `{reply}` is over 40 characters");
            }
            Ok(reply.to_owned())
        })
        .collect()
}

fn parse_icons(style: Option<&str>, raw: Vec<RawIcon>) -> Result<IconSet> {
    let style = match style {
        None | Some("unicode") => IconStyle::Unicode,
        Some("off") => IconStyle::Off,
        Some(other) => bail!("invalid icons `{other}`: expected \"unicode\" or \"off\""),
    };
    let mut names = HashSet::new();
    let mut overrides = Vec::with_capacity(raw.len());
    for icon in raw {
        if icon.glyph.is_empty() {
            bail!("the icon for `{}` has an empty glyph", icon.profile);
        }
        if !names.insert(icon.profile.clone()) {
            bail!("the icon for `{}` is defined twice", icon.profile);
        }
        let color = icon.color.as_deref().map(parse_color).transpose()?;
        let glyph = icon.glyph;
        overrides.push((icon.profile, ProfileIcon { glyph, color }));
    }
    Ok(IconSet { style, overrides })
}

/// Parses `#rrggbb`.
fn parse_color(text: &str) -> Result<Color> {
    text.strip_prefix('#')
        // `from_str_radix` alone would take a sign and any length.
        .filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .map(Color::from_u32)
        .with_context(|| format!("invalid color `{text}`: expected \"#rrggbb\""))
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
        assert!(!config.nerd_font);
        assert!(config.diff_highlight);
        assert!(config.animations);
        assert!(config.update_check);
        assert_eq!(config.icons, IconSet::default());
        assert_eq!(config.icons.style, IconStyle::Unicode);
        assert!(config.profiles.is_empty());
        assert_eq!(config.web, Web::default());
    }

    #[test]
    fn the_web_section_is_read() {
        let config = parse(
            "[web]\nenabled = true\nport = 0\nbind = \"::1\"\nreply = true\nallow_lan_reply = true\nspawn = true\nquick_replies = [\" go on \"]",
        )
        .unwrap();
        assert_eq!(
            config.web,
            Web {
                enabled: true,
                bind: WebBind::Ip("::1".parse().unwrap()),
                port: 0,
                reply: true,
                allow_lan_reply: true,
                spawn: true,
                quick_replies: vec!["go on".to_owned()],
            }
        );
        let config = parse("[web]\nenabled = true").unwrap();
        assert_eq!(config.web.bind, Web::default().bind);
        assert_eq!(config.web.port, 7878);
        assert!(!config.web.reply);
        assert!(!config.web.allow_lan_reply);
        assert!(!config.web.spawn);
        let config = parse("[web]\nbind = \"Tailscale\"").unwrap();
        assert_eq!(config.web.bind, WebBind::Tailscale);
    }

    #[test]
    fn a_bad_web_section_is_an_error() {
        assert!(error("[web]\nbind = \"localhost\"").contains("invalid web bind `localhost`"));
        assert!(error("[web]\nport = 70000").contains("port"));
        assert!(error("[web]\ntoken = \"x\"").contains("token"));
    }

    #[test]
    fn web_quick_replies_are_checked() {
        let replies = |list: &str| format!("[web]\nquick_replies = [{list}]");
        let none = parse(&replies("")).unwrap();
        assert!(none.web.quick_replies.is_empty());
        let long = "é".repeat(40);
        parse(&replies(&format!("\"{long}\""))).unwrap();
        assert!(error(&replies(&format!("\"{long}x\""))).contains("over 40"));
        assert!(error(&replies(&"\"a\",".repeat(9))).contains("at most 8"));
        assert!(error(&replies("\"\"")).contains("empty entry"));
        assert!(error(&replies("\"   \"")).contains("empty entry"));
        assert!(error(&replies(r#""a\nb""#)).contains("control character"));
    }

    #[test]
    fn the_push_section_is_read() {
        assert_eq!(parse("").unwrap().push, None);
        assert_eq!(parse("[push]\ndelay_s = 5").unwrap().push, None);
        let config = parse(
            "[push]\nurl = \"https://ntfy.sh/t\"\ntoken = \"tk\"\ndelay_s = 0\nactions = true",
        )
        .unwrap();
        assert_eq!(
            config.push,
            Some(Push {
                url: "https://ntfy.sh/t".to_owned(),
                token: Some("tk".to_owned()),
                delay: Duration::ZERO,
                actions: true,
            })
        );
        let config = parse("[push]\nurl = \"http://100.64.0.1/t\"").unwrap();
        assert_eq!(
            config.push,
            Some(Push {
                url: "http://100.64.0.1/t".to_owned(),
                token: None,
                delay: Duration::from_secs(30),
                actions: false,
            })
        );
    }

    #[test]
    fn a_bad_push_section_is_an_error() {
        assert!(error("[push]\nurl = \"ntfy.sh/t\"").contains("invalid push url"));
        assert!(error("[push]\ntoken = \"tk\"").contains("no `url`"));
        assert!(error("[push]\ntopic = \"t\"").contains("topic"));
        assert!(error("[push]\nactions = \"yes\"").contains("actions"));
    }

    #[test]
    fn the_awake_section_is_read() {
        let grace = |text| parse(text).unwrap().awake.map(|awake| awake.grace);
        let half_hour = Some(Duration::from_secs(30 * 60));
        assert_eq!(grace(""), half_hour);
        assert_eq!(grace("[awake]\nenabled = true"), half_hour);
        assert_eq!(grace("[awake]\ngrace_min = 0"), Some(Duration::ZERO));
        assert_eq!(
            grace("[awake]\ngrace_min = 1"),
            Some(Duration::from_secs(60))
        );
        assert_eq!(grace("[awake]\nenabled = false\ngrace_min = 1"), None);
    }

    #[test]
    fn a_bad_awake_section_is_an_error() {
        assert!(error("[awake]\ngrace = 1").contains("grace"));
        assert!(error("[awake]\ngrace_min = -1").contains("grace_min"));
        assert!(error("[awake]\nenabled = \"no\"").contains("enabled"));
    }

    #[test]
    fn every_setting_is_read() {
        let config = parse(
            r#"
            prefix = "C-a"
            notify_cmd = "notify-send"
            agent_hooks = false
            mouse = false
            nerd_font = true
            diff_highlight = false
            animations = false
            layout = "zoomed"
            max_tiles = 6
            update_check = false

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
        assert!(config.nerd_font);
        assert!(!config.diff_highlight);
        assert!(!config.animations);
        assert!(!config.update_check);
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
    fn parses_diff_split() {
        assert_eq!(parse("").unwrap().diff_split, DiffSplit::Auto);
        for (value, split) in [
            ("auto", DiffSplit::Auto),
            ("on", DiffSplit::On),
            ("off", DiffSplit::Off),
        ] {
            let config = parse(&format!("diff_split = \"{value}\"")).unwrap();
            assert_eq!(config.diff_split, split);
        }
        assert!(error("diff_split = \"wide\"").contains("invalid diff_split"));
    }

    #[test]
    fn parses_away_digest_min() {
        assert_eq!(parse("").unwrap().away_digest_min, 5);
        assert_eq!(parse("away_digest_min = 0").unwrap().away_digest_min, 0);
        assert_eq!(parse("away_digest_min = 30").unwrap().away_digest_min, 30);
        assert!(parse("away_digest_min = -1").is_err());
    }

    #[test]
    fn parses_sidebar_order() {
        assert_eq!(parse("").unwrap().sidebar_order, SidebarOrder::Attention);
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
    fn parses_sidebar_width() {
        assert_eq!(parse("").unwrap().sidebar_width, 30);
        for width in [20, 45, 80] {
            let config = parse(&format!("sidebar_width = {width}")).unwrap();
            assert_eq!(config.sidebar_width, width);
        }
    }

    #[test]
    fn rejects_bad_sidebar_width() {
        for width in ["19", "81", "-1", "70000"] {
            let e = error(&format!("sidebar_width = {width}"));
            let expected = format!("invalid sidebar_width {width}: expected 20 to 80");
            assert!(e.contains(&expected), "{e}");
        }
    }

    #[test]
    fn parses_theme() {
        assert_eq!(parse("").unwrap().theme, default_theme());
        assert!(parse("").unwrap().themes.is_empty());
        let config = parse("theme = \"tokyo-night\"").unwrap();
        assert_eq!(config.theme.name, "tokyo-night");
        assert_eq!(config.theme.theme, Theme::parse("tokyo-night").unwrap());
    }

    #[test]
    fn custom_themes_extend_a_preset() {
        let config = parse(
            "theme = \"mine\"\n\
             [themes.mine]\nextends = \"nord\"\naccent = \"#010203\"\n\
             [themes.mine.syntax]\ntype = \"#040506\"\n\
             [themes.also]\n",
        )
        .unwrap();
        let names: Vec<&str> = config.themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["also", "mine"]);
        assert_eq!(config.themes[0].theme, Theme::default());
        let mut expected = Theme::parse("nord").unwrap();
        expected.set("accent", Color::from_u32(0x010203)).unwrap();
        expected
            .set_syntax("type", Color::from_u32(0x040506))
            .unwrap();
        assert_eq!(config.theme.name, "mine");
        assert_eq!(config.theme.theme, expected);
        assert_eq!(config.themes[1], config.theme);
    }

    #[test]
    fn unset_syntax_colors_take_the_custom_text() {
        let config = parse(
            "[themes.mine]\ntext = \"#010203\"\n\
             [themes.mine.syntax]\ncomment = \"#040506\"\n",
        )
        .unwrap();
        let mut expected = Theme::default();
        expected.set("text", Color::from_u32(0x010203)).unwrap();
        expected
            .set_syntax("comment", Color::from_u32(0x040506))
            .unwrap();
        assert_eq!(config.themes[0].theme, expected);
    }

    #[test]
    fn rejects_bad_custom_themes() {
        let cases: [(&str, &[&str]); 7] = [
            ("[themes.\"\"]", &["empty name"]),
            ("[themes.nord]", &["`nord`", "preset"]),
            (
                "[themes.mine]\nextends = \"other\"\n[themes.other]",
                &["`mine`", "extends", "`other`"],
            ),
            (
                "[themes.mine]\naccnt = \"#010203\"",
                &["`mine`", "`accnt`", "accent"],
            ),
            (
                "[themes.mine]\naccent = \"red\"",
                &["`mine`", "`accent`", "#rrggbb"],
            ),
            (
                "[themes.mine.syntax]\nkind = \"#010203\"",
                &["`mine`", "`kind`", "type"],
            ),
            (
                "[themes.mine.syntax]\ntype = \"#12\"",
                &["`mine`", "`type`", "#rrggbb"],
            ),
        ];
        for (text, parts) in cases {
            let e = error(text);
            for part in parts {
                assert!(e.contains(part), "{text}: {e}");
            }
        }
    }

    #[test]
    fn rejects_unknown_theme() {
        let e = error("theme = \"solarized\"\n[themes.mine]");
        for part in ["solarized", "tokyo-night", "mine"] {
            assert!(e.contains(part), "{e}");
        }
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
        assert!(error(&format!("{profile}hooks = \"gemini\"")).contains("gemini"));
        assert!(error("layout = \"grid\"").contains("grid"));
        assert!(error(&format!("{profile}prompt = \"pasted\"")).contains("pasted"));
    }

    #[test]
    fn parses_overlap_ignore() {
        assert_eq!(parse("").unwrap().overlap_ignore, None);
        let none = parse("overlap_ignore = []").unwrap();
        assert_eq!(none.overlap_ignore, Some(Vec::new()));
        let some = parse("overlap_ignore = [\"Cargo.lock\", \"dist/\"]").unwrap();
        assert_eq!(
            some.overlap_ignore,
            Some(vec!["Cargo.lock".to_owned(), "dist/".to_owned()])
        );
        assert!(error("overlap_ignore = [\"a\", \"\"]").contains("empty entry"));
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
    fn parses_icons() {
        let config = parse(
            r##"
            icons = "off"

            [[icon]]
            profile = "claude"
            glyph = "C"
            color = "#D97757"

            [[icon]]
            profile = "aider"
            glyph = "A"
            "##,
        )
        .unwrap();
        assert_eq!(config.icons.style, IconStyle::Off);
        let claude = ProfileIcon {
            glyph: "C".to_owned(),
            color: Some(Color::from_u32(0xD97757)),
        };
        let aider = ProfileIcon {
            glyph: "A".to_owned(),
            color: None,
        };
        assert_eq!(
            config.icons.overrides,
            [("claude".to_owned(), claude), ("aider".to_owned(), aider)]
        );
    }

    #[test]
    fn rejects_bad_icon_style() {
        let e = error("icons = \"image\"");
        assert!(e.contains("image") && e.contains("unicode"), "{e}");
        assert!(e.contains("off"), "{e}");
    }

    #[test]
    fn rejects_bad_icons() {
        let icon = "[[icon]]\nprofile = \"a\"\nglyph = \"A\"\n";
        for color in ["red", "#fff", "#+12345", "#gggggg", "d97757"] {
            let e = error(&format!("{icon}color = \"{color}\""));
            assert!(e.contains("#rrggbb"), "{color}: {e}");
        }
        let empty = "[[icon]]\nprofile = \"a\"\nglyph = \"\"";
        assert!(error(empty).contains("empty glyph"));
        assert!(error(&icon.repeat(2)).contains("defined twice"));
        assert!(error(&format!("{icon}size = 2")).contains("size"));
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

    fn saved(before: &str, name: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, before).unwrap();
        save_theme(&path, name).unwrap();
        std::fs::read_to_string(&path).unwrap()
    }

    #[test]
    fn save_sidebar_width_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let web = "[web]\n# the phone\nenabled = true\n";
        let before = format!("# mine\ntheme = \"tokyo-night\" # dark\n\n{web}");
        std::fs::write(&path, before).unwrap();
        save_sidebar_width(&path, 45).unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        let top = "# mine\ntheme = \"tokyo-night\" # dark\nsidebar_width = 45\n";
        assert_eq!(after, format!("{top}\n{web}"));
    }

    #[test]
    fn save_theme_keeps_the_trailing_comment() {
        let before = "# mine\nprefix = \"C-a\"\ntheme = \"default\" # dark\n";
        let after = saved(before, "tokyo-night");
        assert_eq!(
            after,
            "# mine\nprefix = \"C-a\"\ntheme = \"tokyo-night\" # dark\n"
        );
    }

    #[test]
    fn save_theme_adds_the_key_before_the_profiles() {
        let profile = "[[profile]]\nname = \"a\"\ncommand = [\"a\"]\n";
        let after = saved(&format!("mouse = false\n\n{profile}"), "tokyo-night");
        assert_eq!(
            after,
            format!("mouse = false\ntheme = \"tokyo-night\"\n\n{profile}")
        );
    }

    #[test]
    fn save_theme_creates_a_missing_file_and_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("octo").join("config.toml");
        save_theme(&path, "default").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "theme = \"default\"\n");
    }

    #[test]
    fn save_theme_leaves_a_broken_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for before in ["prefix = ", "prefx = \"C-a\"\n", "[theme]\na = 1\n"] {
            std::fs::write(&path, before).unwrap();
            let message = format!("{:#}", save_theme(&path, "tokyo-night").unwrap_err());
            assert!(message.contains(&path.display().to_string()), "{message}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        }
        std::fs::write(&path, "").unwrap();
        assert!(save_theme(&path, "solarized").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
    }

    #[test]
    fn save_theme_takes_a_custom_name_and_keeps_its_table() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let table = "[themes.mine]\nextends = \"nord\" # base\naccent = \"#010203\"\n";
        std::fs::write(&path, table).unwrap();
        save_theme(&path, "mine").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, format!("theme = \"mine\"\n{table}"));
    }

    #[test]
    fn save_theme_keeps_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("dotfiles.toml");
        let path = dir.path().join("config.toml");
        std::fs::write(&target, "").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        save_theme(&path, "tokyo-night").unwrap();
        assert!(path.is_symlink());
        let text = std::fs::read_to_string(&target).unwrap();
        assert_eq!(text, "theme = \"tokyo-night\"\n");
    }

    #[test]
    fn save_theme_keeps_the_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        save_theme(&path, "tokyo-night").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }
}
