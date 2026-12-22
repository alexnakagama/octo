//! End-to-end: the real `octo` binary reached through a fake `ssh` that runs the
//! remote command on this machine, in private directories.

use std::error::Error;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use octo_client::{ClientError, Remote};
use octo_protocol::{ClientKind, ClientMsg, ServerMsg, SpawnRequest};

type TestResult = Result<(), Box<dyn Error>>;

const OCTO: &str = env!("CARGO_BIN_EXE_octo");
const SESSION: &str = "e2e";
const TIMEOUT: Duration = Duration::from_secs(20);

/// The other machine: its directories and the `ssh` that reaches it. Stops its
/// daemon when dropped, however the test ends.
struct Host {
    dir: tempfile::TempDir,
}

impl Host {
    fn new() -> Result<Self, Box<dyn Error>> {
        let host = Self {
            dir: tempfile::tempdir()?,
        };
        let root = host.dir.path();
        std::fs::create_dir_all(root.join("bin"))?;
        std::fs::create_dir_all(root.join("home/.local/bin"))?;
        // Where the remote command looks for it.
        symlink(OCTO, root.join("home/.local/bin/octo"))?;

        let root = root.display();
        std::fs::write(
            host.ssh(),
            format!(
                "#!/bin/sh\n\
                 export HOME='{root}/home' XDG_RUNTIME_DIR='{root}/run' \
                 XDG_STATE_HOME='{root}/state' XDG_CONFIG_HOME='{root}/config' \
                 SHELL=/bin/sh PATH=/usr/bin:/bin OCTO_NO_UPDATE_CHECK=1 OCTO_AGENT_HOOKS=off\n\
                 unset OCTO_SESSION OCTO_PANE_ID OCTO_NOTIFY_CMD\n\
                 for command; do :; done\n\
                 exec /bin/sh -c \"$command\"\n"
            ),
        )?;
        std::fs::set_permissions(host.ssh(), std::fs::Permissions::from_mode(0o755))?;
        Ok(host)
    }

    fn ssh(&self) -> PathBuf {
        self.dir.path().join("bin/ssh")
    }

    fn remote(&self) -> Remote {
        Remote {
            program: self.ssh().into(),
            host: "devbox".to_owned(),
            session: SESSION.to_owned(),
        }
    }

    /// `octo --host devbox <args>`, run on this side.
    fn octo(&self, args: &[&str]) -> std::io::Result<Output> {
        let bin: &Path = &self.dir.path().join("bin");
        let config = self.dir.path().join("local-config");
        Command::new(OCTO)
            .args(["--host", "devbox", "--session", SESSION])
            .args(args)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("XDG_CONFIG_HOME", config)
            .output()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.octo(&["kill-server"]);
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_is_used_over_ssh() -> TestResult {
    let host = Host::new()?;
    let remote = host.remote();

    let stopped = remote.connect(ClientKind::Attach, false, true).await;
    assert!(matches!(stopped, Err(ClientError::NotRunning)));
    assert_eq!(stdout(&host.octo(&["ls", "--json"])?), "[]\n");

    let (mut conn, welcome, info) =
        tokio::time::timeout(TIMEOUT, remote.connect(ClientKind::Attach, true, true)).await??;
    assert!(welcome.panes.is_empty());
    assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
    assert!(info.home.ends_with("/home"), "{}", info.home);

    conn.send(&ClientMsg::Spawn(SpawnRequest {
        command: vec![
            "sh".into(),
            "-c".into(),
            "echo hi-over-ssh; sleep 30".into(),
        ],
        name: Some("far".into()),
        cwd: Some(info.home),
        ..SpawnRequest::profile("shell")
    }))
    .await?;
    let mut seen = String::new();
    tokio::time::timeout(TIMEOUT, async {
        while !seen.contains("hi-over-ssh") {
            if let ServerMsg::Output { data, .. } | ServerMsg::Snapshot { data, .. } =
                conn.recv().await?
            {
                seen.push_str(&String::from_utf8_lossy(&data));
            }
        }
        Ok::<_, ClientError>(())
    })
    .await??;
    drop(conn);

    // A new client, as after a drop, gets the screen again.
    let (mut conn, welcome, _) =
        tokio::time::timeout(TIMEOUT, remote.connect(ClientKind::Attach, false, true)).await??;
    assert_eq!(welcome.panes.len(), 1);
    tokio::time::timeout(TIMEOUT, async {
        loop {
            if let ServerMsg::Snapshot { data, .. } = conn.recv().await?
                && String::from_utf8_lossy(&data).contains("hi-over-ssh")
            {
                return Ok::<_, ClientError>(());
            }
        }
    })
    .await??;

    let listed = host.octo(&["ls"])?;
    assert!(listed.status.success(), "{listed:?}");
    assert!(stdout(&listed).contains("far"), "{listed:?}");

    // The exit code of the command on the other machine comes back.
    let timed_out = host.octo(&["wait", "far", "--until", "exited", "--timeout", "1"])?;
    assert_eq!(timed_out.status.code(), Some(2), "{timed_out:?}");
    Ok(())
}
