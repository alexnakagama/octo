//! `octo statusline`: Claude Code's status line command in octo panes
//! (ADR 0069). It reports the context window Claude Code pipes to it, then
//! runs the user's own status line with the same input and passes its output
//! on, so the user sees what they saw without octo.
//!
//! Like `octo hook`, it must never break the agent: outside octo, or when the
//! daemon is gone, it only runs the user's status line.

use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::time::Duration;

use octo_client::connect;
use octo_core::claude_settings;
use octo_protocol::{ClientKind, ClientMsg, ENV_PANE_ID, ENV_SOCKET, PaneId};
use serde_json::Value;
use tokio::io::AsyncWriteExt;

/// How long the report may take; the user's status line waits for nothing.
const REPORT_TIMEOUT: Duration = Duration::from_millis(500);
/// Limits on reading the payload.
const PAYLOAD_TIMEOUT: Duration = Duration::from_secs(1);
const PAYLOAD_MAX: u64 = 1024 * 1024;
/// Set for the user's status line, so a status line that is itself
/// `octo statusline` doesn't run itself forever.
const ENV_INNER: &str = "OCTO_STATUSLINE";

/// The context window size Claude Code reported, if it has one yet.
fn window(payload: &Value) -> Option<u64> {
    payload
        .pointer("/context_window/context_window_size")?
        .as_u64()
        .filter(|&w| w > 0)
}

/// The folder whose project settings Claude Code reads.
fn project_dir(payload: &Value) -> Option<PathBuf> {
    ["/workspace/project_dir", "/cwd"]
        .iter()
        .find_map(|at| payload.pointer(at)?.as_str().filter(|s| !s.is_empty()))
        .map(PathBuf::from)
}

/// The user's status line command: the one given, else the one their Claude
/// Code settings set.
fn user_command(given: Option<String>, payload: &Value) -> Option<String> {
    given.filter(|c| !c.trim().is_empty()).or_else(|| {
        let project = project_dir(payload);
        let config = claude_settings::config_dir();
        claude_settings::find_status_line(project.as_deref(), config.as_deref())
            .map(|line| line.command)
    })
}

/// Everything piped to us, if it arrives in time.
async fn read_payload() -> Option<String> {
    if std::io::stdin().is_terminal() {
        return None;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    // A plain thread, which doesn't delay our exit if stdin stays open.
    std::thread::Builder::new()
        .spawn(move || {
            let mut payload = String::new();
            let read = std::io::stdin()
                .take(PAYLOAD_MAX)
                .read_to_string(&mut payload);
            let _ = tx.send(read.ok().map(|_| payload));
        })
        .ok()?;
    tokio::time::timeout(PAYLOAD_TIMEOUT, rx).await.ok()?.ok()?
}

/// Tells the daemon the pane's window, if we are in an octo pane.
async fn report(window: Option<u64>) {
    let (Some(window), Some(pane), Some(socket)) = (
        window,
        std::env::var(ENV_PANE_ID)
            .ok()
            .and_then(|s| s.parse::<PaneId>().ok()),
        std::env::var_os(ENV_SOCKET).map(PathBuf::from),
    ) else {
        return;
    };
    let send = async {
        let (mut conn, _) = connect(&socket, ClientKind::Control).await.ok()?;
        conn.request(&ClientMsg::ContextWindow { pane, window })
            .await
            .ok()
    };
    let _ = tokio::time::timeout(REPORT_TIMEOUT, send).await;
}

/// Runs `command` through the shell with `payload` on stdin, as Claude Code
/// would, and returns its stdout and exit code.
async fn run_user(command: &str, payload: &str, cwd: Option<&Path>) -> (Vec<u8>, ExitCode) {
    let mut cmd = tokio::process::Command::new("/bin/sh");
    cmd.arg("-c")
        .arg(command)
        .env(ENV_INNER, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true);
    if let Some(dir) = cwd.filter(|d| d.is_dir()) {
        cmd.current_dir(dir);
    }
    let Ok(mut child) = cmd.spawn() else {
        return (Vec::new(), ExitCode::FAILURE);
    };
    if let Some(mut stdin) = child.stdin.take() {
        let payload = payload.to_owned();
        // Written beside the wait, so a script that prints before it reads
        // can't block on a full pipe.
        tokio::spawn(async move {
            let _ = stdin.write_all(payload.as_bytes()).await;
        });
    }
    match child.wait_with_output().await {
        Ok(out) => {
            let code = out
                .status
                .code()
                .and_then(|c| u8::try_from(c).ok())
                .map_or(ExitCode::FAILURE, ExitCode::from);
            (out.stdout, code)
        }
        Err(_) => (Vec::new(), ExitCode::FAILURE),
    }
}

pub async fn run(given: Option<String>) -> ExitCode {
    if std::env::var_os(ENV_INNER).is_some() {
        return ExitCode::SUCCESS; // Our own status line, run by ourselves.
    }
    let payload = read_payload().await.unwrap_or_default();
    let value: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
    let cwd = value.get("cwd").and_then(Value::as_str).map(PathBuf::from);
    let user = async {
        match user_command(given, &value) {
            Some(command) => run_user(&command, &payload, cwd.as_deref()).await,
            None => (Vec::new(), ExitCode::SUCCESS),
        }
    };
    let ((out, code), ()) = tokio::join!(user, report(window(&value)));
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(&out);
    let _ = stdout.flush();
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_window_size() {
        let payload = |window: &str| -> Value {
            serde_json::from_str(&format!(
                r#"{{"context_window":{{"context_window_size":{window},"used_percentage":null}}}}"#
            ))
            .unwrap()
        };
        assert_eq!(window(&payload("400000")), Some(400_000));
        assert_eq!(window(&payload("0")), None);
        assert_eq!(window(&payload("null")), None);
        assert_eq!(window(&Value::Null), None);
    }

    #[test]
    fn project_dir_prefers_the_workspace() {
        let both = serde_json::json!({"cwd": "/a/sub", "workspace": {"project_dir": "/a"}});
        assert_eq!(project_dir(&both), Some(PathBuf::from("/a")));
        let cwd = serde_json::json!({"cwd": "/a/sub", "workspace": {"project_dir": ""}});
        assert_eq!(project_dir(&cwd), Some(PathBuf::from("/a/sub")));
        assert_eq!(project_dir(&Value::Null), None);
    }

    #[test]
    fn a_given_command_beats_the_settings() {
        let payload = Value::Null;
        assert_eq!(
            user_command(Some("echo hi".into()), &payload).as_deref(),
            Some("echo hi")
        );
    }

    #[tokio::test]
    async fn runs_the_users_command_with_the_payload() {
        let (out, code) = run_user("cat; echo; echo done", r#"{"a":1}"#, None).await;
        assert_eq!(String::from_utf8(out).unwrap(), "{\"a\":1}\ndone\n");
        assert_eq!(code, ExitCode::SUCCESS);

        let (out, code) = run_user("echo no; exit 3", "", None).await;
        assert_eq!(out, b"no\n");
        assert_eq!(code, ExitCode::from(3));
    }

    #[tokio::test]
    async fn the_users_command_sees_that_it_runs_inside() {
        let (out, _) = run_user(&format!("printf %s \"${ENV_INNER}\""), "", None).await;
        assert_eq!(out, b"1");
    }
}
