//! Reaching the daemon on another machine: `ssh` runs `octo proxy` there, and
//! the protocol travels over its stdin and stdout.

use std::ffi::OsString;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use octo_protocol::ClientKind;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};

use crate::{ClientError, Connection, MsgReader, MsgWriter, Welcome, handshake};

/// Starts the line `octo proxy` prints before it copies protocol bytes.
const PREAMBLE: &[u8; 13] = b"octo-proxy/1 ";

/// How much a login shell may print ahead of the preamble.
const MAX_NOISE: usize = 64 * 1024;

/// Longest preamble or stderr line kept.
const MAX_LINE: usize = 4096;

/// How long `ssh` gets to exit once it has nothing more to say.
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

/// A session on another machine.
#[derive(Debug, Clone)]
pub struct Remote {
    /// The `ssh` to run.
    pub program: OsString,
    pub host: String,
    pub session: String,
}

/// What the other machine said about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteInfo {
    /// Its octo version.
    pub version: String,
    /// The home directory there.
    pub home: String,
}

impl Remote {
    /// `ssh` running `octo <args>` on the host. With `batch` it fails rather
    /// than prompt for anything.
    pub fn command(&self, args: &[String], batch: bool) -> Command {
        let mut command = Command::new(&self.program);
        command.args([
            "-T",
            "-o",
            "ServerAliveInterval=5",
            "-o",
            "ServerAliveCountMax=3",
        ]);
        if batch {
            command.args(["-o", "BatchMode=yes"]);
        }
        command
            .arg("--")
            .arg(&self.host)
            .arg(remote_command(&self.session, args));
        command
    }

    /// Connects through `octo proxy` on the host and performs the handshake.
    /// `start` lets the proxy launch a daemon if none is running.
    pub async fn connect(
        &self,
        kind: ClientKind,
        start: bool,
        batch: bool,
    ) -> Result<(Connection, Welcome, RemoteInfo), ClientError> {
        if self.host.is_empty() || self.host.starts_with('-') {
            return Err(ClientError::Ssh(format!("invalid host {:?}", self.host)));
        }
        let mut args = vec!["proxy".to_owned()];
        if start {
            args.push("--start".to_owned());
        }
        let mut child = self
            .command(&args, batch)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                let program = self.program.to_string_lossy();
                ClientError::Ssh(format!("could not run {program}: {e}"))
            })?;
        let (Some(stdin), Some(mut stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(ClientError::Ssh("no pipes to ssh".to_owned()));
        };
        let last_line = Arc::new(Mutex::new(String::new()));
        let drain = tokio::spawn(keep_last_line(stderr, Arc::clone(&last_line)));

        let Some(line) = read_preamble(&mut stdout).await? else {
            drop(stdin);
            let code = exit_code(&mut child).await;
            // Not forever: something ssh left behind may hold the pipe open.
            let _ = tokio::time::timeout(Duration::from_secs(1), drain).await;
            let said = last_line
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            return Err(match code {
                Some(127) => ClientError::RemoteMissing,
                Some(255) if said.is_empty() => ClientError::Ssh("connection failed".to_owned()),
                Some(255) => ClientError::Ssh(said),
                _ => ClientError::RemoteTooOld,
            });
        };
        let info = parse_preamble(&line, start)?;
        let reader = MsgReader {
            io: Box::new(stdout),
            child: Some(child),
        };
        let (conn, welcome) = handshake(reader, MsgWriter(Box::new(stdin)), kind).await?;
        Ok((conn, welcome, info))
    }
}

/// The command line the remote login shell is given. A plain ssh command skips
/// the login profile, and a daemon started that way would not find the agents.
fn remote_command(session: &str, args: &[String]) -> String {
    let mut inner = format!(
        "exec env PATH=\"$PATH:$HOME/.local/bin:$HOME/.cargo/bin\" OCTO_SESSION={} octo",
        quote(session)
    );
    for arg in args {
        inner.push(' ');
        inner.push_str(&quote(arg));
    }
    format!("exec $SHELL -lc {}", quote(&inner))
}

/// `value` as one single-quoted shell word.
fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// The rest of the preamble line, skipping whatever comes before it. Reads one
/// byte at a time: what follows the newline belongs to the protocol.
async fn read_preamble(io: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Option<String>> {
    let mut tail = [0; PREAMBLE.len()];
    let mut read = 0;
    let mut byte = [0];
    while tail != *PREAMBLE {
        if read == MAX_NOISE + PREAMBLE.len() || io.read(&mut byte).await? == 0 {
            return Ok(None);
        }
        tail.rotate_left(1);
        tail[PREAMBLE.len() - 1] = byte[0];
        read += 1;
    }
    let mut line = Vec::new();
    while line.len() < MAX_LINE && io.read(&mut byte).await? != 0 {
        if byte[0] == b'\n' {
            return Ok(Some(String::from_utf8_lossy(&line).into_owned()));
        }
        line.push(byte[0]);
    }
    Ok(None)
}

fn parse_preamble(line: &str, start: bool) -> Result<RemoteInfo, ClientError> {
    if line == "not-running" {
        return Err(ClientError::NotRunning);
    }
    if let Some(message) = line.strip_prefix("error ") {
        return Err(if start {
            ClientError::StartFailed(message.to_owned())
        } else {
            std::io::Error::other(message.to_owned()).into()
        });
    }
    line.strip_prefix("ok ")
        .and_then(|rest| rest.split_once(' '))
        .map(|(version, home)| RemoteInfo {
            version: version.to_owned(),
            home: home.to_owned(),
        })
        .ok_or_else(|| ClientError::Protocol(format!("preamble {line:?}")))
}

/// The exit code, killing the process if it does not end by itself.
async fn exit_code(child: &mut Child) -> Option<i32> {
    match tokio::time::timeout(EXIT_TIMEOUT, child.wait()).await {
        Ok(status) => status.ok()?.code(),
        Err(_) => {
            let _ = child.kill().await;
            None
        }
    }
}

/// Drains `io`, so `ssh` never blocks on it, remembering its last line.
async fn keep_last_line(mut io: impl AsyncRead + Unpin, last: Arc<Mutex<String>>) {
    let keep = |line: &mut Vec<u8>| {
        let text = String::from_utf8_lossy(line).trim().to_owned();
        if !text.is_empty() {
            *last.lock().unwrap_or_else(PoisonError::into_inner) = text;
        }
        line.clear();
    };
    let mut line = Vec::new();
    let mut buf = [0; 1024];
    while let Ok(n @ 1..) = io.read(&mut buf).await {
        for &byte in &buf[..n] {
            if byte == b'\n' {
                keep(&mut line);
            } else if line.len() < MAX_LINE {
                line.push(byte);
            }
        }
    }
    keep(&mut line);
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use octo_protocol::{ServerMsg, write_msg};

    use super::*;

    type TestResult = Result<(), Box<dyn Error>>;

    /// An executable shell script, ready to be spawned.
    fn script(path: &Path, body: &str) -> TestResult {
        std::fs::write(
            path,
            format!("#!/bin/sh\n[ \"$1\" = --probe ] && exit 0\n{body}\n"),
        )?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
        // Another test's fork can briefly hold the file open for writing.
        while let Err(e) = std::process::Command::new(path).arg("--probe").status() {
            if e.kind() != std::io::ErrorKind::ExecutableFileBusy {
                return Err(e.into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    async fn connect_to(
        body: &str,
    ) -> Result<Result<(Connection, Welcome, RemoteInfo), ClientError>, Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let ssh = dir.path().join("ssh");
        let mut frame = Vec::new();
        write_msg(
            &mut frame,
            &ServerMsg::Welcome {
                server_version: "9.9.9".to_owned(),
                panes: Vec::new(),
                workspaces: Vec::new(),
                profiles: vec!["claude".to_owned()],
                away: None,
            },
        )
        .await?;
        std::fs::write(dir.path().join("welcome"), frame)?;
        script(&ssh, &format!("cd {}\n{body}", dir.path().display()))?;
        let remote = Remote {
            program: ssh.into(),
            host: "devbox".to_owned(),
            session: "default".to_owned(),
        };
        Ok(remote.connect(ClientKind::Control, false, true).await)
    }

    #[tokio::test]
    async fn remote_connect_skips_shell_noise_and_shakes_hands() -> TestResult {
        let (_conn, welcome, info) = connect_to(
            "echo 'Welcome to devbox'; printf 'no newline: '\n\
             echo 'octo-proxy/1 ok 1.2.3 /home/a b'\n\
             cat welcome; cat >/dev/null",
        )
        .await??;
        assert_eq!(welcome.profiles, ["claude"]);
        assert_eq!(
            info,
            RemoteInfo {
                version: "1.2.3".to_owned(),
                home: "/home/a b".to_owned(),
            }
        );
        Ok(())
    }

    #[tokio::test]
    async fn remote_connect_sorts_out_failures() -> TestResult {
        let not_running = connect_to("echo 'octo-proxy/1 not-running'").await?;
        assert!(matches!(not_running, Err(ClientError::NotRunning)));

        let missing = connect_to("echo 'env: octo: not found' >&2; exit 127").await?;
        assert!(matches!(missing, Err(ClientError::RemoteMissing)));

        let refused = connect_to("echo banner >&2; echo 'Permission denied' >&2; exit 255").await?;
        assert!(matches!(refused, Err(ClientError::Ssh(m)) if m == "Permission denied"));

        let old = connect_to("echo 'unrecognized subcommand' >&2; exit 2").await?;
        assert!(matches!(old, Err(ClientError::RemoteTooOld)));

        let noisy = connect_to("head -c 70000 /dev/zero; cat >/dev/null").await?;
        assert!(matches!(noisy, Err(ClientError::RemoteTooOld)));
        Ok(())
    }

    #[tokio::test]
    async fn remote_connect_rejects_hosts_that_look_like_options() {
        for host in ["", "-oProxyCommand=true"] {
            let remote = Remote {
                program: "false".into(),
                host: host.to_owned(),
                session: "default".to_owned(),
            };
            let result = remote.connect(ClientKind::Control, false, true).await;
            assert!(matches!(result, Err(ClientError::Ssh(m)) if m.starts_with("invalid host")));
        }
    }

    #[test]
    fn remote_command_is_passed_to_ssh_after_its_options() {
        let remote = Remote {
            program: "ssh".into(),
            host: "devbox".to_owned(),
            session: "work".to_owned(),
        };
        let args = |batch| -> Vec<String> {
            remote
                .command(&["ls".to_owned()], batch)
                .as_std()
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let command = remote_command("work", &["ls".to_owned()]);
        assert_eq!(
            args(false),
            [
                "-T",
                "-o",
                "ServerAliveInterval=5",
                "-o",
                "ServerAliveCountMax=3",
                "--",
                "devbox",
                &command,
            ]
        );
        assert!(args(true).contains(&"BatchMode=yes".to_owned()));
    }

    #[test]
    fn remote_command_keeps_every_value_intact() -> TestResult {
        let home = tempfile::tempdir()?;
        let bin = home.path().join(".local/bin");
        std::fs::create_dir_all(&bin)?;
        script(&bin.join("octo"), "printf '%s\\n' \"$OCTO_SESSION\" \"$@\"")?;
        let args = ["it's", "a b", "$HOME", "`id`; \"x\""].map(str::to_owned);

        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(remote_command("my 'session' $x", &args))
            .env_clear()
            .env("HOME", home.path())
            .env("PATH", "/usr/bin:/bin")
            .env("SHELL", "/bin/sh")
            .output()?;

        assert_eq!(
            String::from_utf8(output.stdout)?,
            "my 'session' $x\nit's\na b\n$HOME\n`id`; \"x\"\n"
        );
        Ok(())
    }
}
