//! Where the daemon's socket, logs, saved state, cache and config file live.

use std::path::PathBuf;

/// Directory, relative to a repository's toplevel, that holds octo's worktrees.
pub const WORKTREE_DIR: &str = ".octo/worktrees";

/// The repository that `path` is in a worktree of, or `path` itself.
pub fn main_repo(path: &str) -> &str {
    let inside = format!("/{WORKTREE_DIR}/");
    path.find(&inside).map_or(path, |at| &path[..at])
}

/// Per-user runtime directory for octo: `$XDG_RUNTIME_DIR/octo`, or
/// `/tmp/octo-<uid>` when that isn't set. Created with mode 0700 by the server.
pub fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("octo"),
        _ => PathBuf::from(format!("/tmp/octo-{}", nix::unistd::getuid())),
    }
}

/// Socket path for a named session.
pub fn socket_path(session: &str) -> PathBuf {
    runtime_dir().join(format!("{session}.sock"))
}

/// Log file path for a named session's daemon.
pub fn log_path(session: &str) -> PathBuf {
    runtime_dir().join(format!("{session}.log"))
}

/// Secret that a session's phone view asks for, kept beside its saved panes so
/// a phone's bookmark survives daemon restarts.
pub fn web_token_path(session: &str) -> PathBuf {
    state_path(session).with_file_name(format!("{session}.web-token"))
}

/// File listing a session's panes, so they survive a daemon restart:
/// `$XDG_STATE_HOME/octo/<session>.panes.json`, or under `~/.local/state/octo`.
/// Unlike the runtime directory, it is kept across reboots.
pub fn state_path(session: &str) -> PathBuf {
    state_dir(
        std::env::var_os("XDG_STATE_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
    .join(format!("{session}.panes.json"))
}

fn state_dir(xdg_state: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    // The XDG spec says relative paths must be ignored.
    if let Some(dir) = xdg_state.filter(|d| d.is_absolute()) {
        return dir.join("octo");
    }
    match home.filter(|d| d.is_absolute()) {
        Some(home) => home.join(".local/state/octo"),
        None => runtime_dir(),
    }
}

/// Where the daemon remembers the last release check, shared by every session:
/// `$XDG_CACHE_HOME/octo/update.json`, or under `~/.cache/octo`.
pub fn update_cache_path() -> PathBuf {
    cache_dir(
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
    .join("update.json")
}

fn cache_dir(xdg_cache: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    // The XDG spec says relative paths must be ignored.
    if let Some(dir) = xdg_cache.filter(|d| d.is_absolute()) {
        return dir.join("octo");
    }
    match home.filter(|d| d.is_absolute()) {
        Some(home) => home.join(".cache/octo"),
        None => runtime_dir(),
    }
}

/// The user's config file: `$XDG_CONFIG_HOME/octo/config.toml`, or
/// `~/.config/octo/config.toml`.
pub fn config_path() -> PathBuf {
    config_dir(
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
    .join("config.toml")
}

fn config_dir(xdg_config: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    // The XDG spec says relative paths must be ignored.
    if let Some(dir) = xdg_config.filter(|d| d.is_absolute()) {
        return dir.join("octo");
    }
    match home.filter(|d| d.is_absolute()) {
        Some(home) => home.join(".config/octo"),
        None => runtime_dir(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_repo_cuts_at_the_worktree_directory() {
        assert_eq!(main_repo("/r/.octo/worktrees/claude"), "/r");
        assert_eq!(main_repo("/r/.octo/worktrees/claude/src"), "/r");
        assert_eq!(main_repo("/r/src"), "/r/src");
        assert_eq!(main_repo("/r/.octo/worktrees"), "/r/.octo/worktrees");
    }

    #[test]
    fn state_dir_prefers_xdg_then_home() {
        let home = Some(PathBuf::from("/home/u"));
        assert_eq!(
            state_dir(Some("/state".into()), home.clone()),
            PathBuf::from("/state/octo")
        );
        let fallback = PathBuf::from("/home/u/.local/state/octo");
        assert_eq!(state_dir(None, home.clone()), fallback);
        assert_eq!(state_dir(Some("".into()), home), fallback);
    }

    #[test]
    fn cache_dir_prefers_xdg_then_home() {
        let home = Some(PathBuf::from("/home/u"));
        assert_eq!(
            cache_dir(Some("/cache".into()), home.clone()),
            PathBuf::from("/cache/octo")
        );
        let fallback = PathBuf::from("/home/u/.cache/octo");
        assert_eq!(cache_dir(None, home.clone()), fallback);
        assert_eq!(cache_dir(Some("relative".into()), home), fallback);
        assert_eq!(cache_dir(None, None), runtime_dir());
    }

    #[test]
    fn config_dir_prefers_xdg_then_home() {
        let home = Some(PathBuf::from("/home/u"));
        assert_eq!(
            config_dir(Some("/cfg".into()), home.clone()),
            PathBuf::from("/cfg/octo")
        );
        let fallback = PathBuf::from("/home/u/.config/octo");
        assert_eq!(config_dir(None, home.clone()), fallback);
        assert_eq!(config_dir(Some("relative".into()), home), fallback);
        assert_eq!(config_dir(None, None), runtime_dir());
    }
}
