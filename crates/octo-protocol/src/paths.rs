//! Where the daemon's socket and logs live.

use std::path::PathBuf;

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
