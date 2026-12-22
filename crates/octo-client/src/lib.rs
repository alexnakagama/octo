//! Client side of the octo protocol: connect, handshake, typed messages.

mod remote;

use std::path::Path;
use std::time::{Duration, Instant};

use octo_protocol::{
    AwayDigest, ClientKind, ClientMsg, FrameError, PROTOCOL_VERSION, PaneInfo, ServerMsg,
    WorkspaceInfo, read_msg, write_msg,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::UnixStream;

pub use remote::{Remote, RemoteInfo};

/// How long to wait for a freshly started daemon to accept connections.
const START_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("no octo server is running")]
    NotRunning,
    #[error("could not start the octo server: {0}")]
    StartFailed(String),
    #[error("server refused the connection: {0}")]
    Rejected(String),
    #[error("unexpected reply from server: {0}")]
    Protocol(String),
    #[error("connection closed by server")]
    Closed,
    #[error("ssh failed: {0}")]
    Ssh(String),
    #[error("octo is not installed on the remote machine")]
    RemoteMissing,
    #[error("octo on the remote machine is too old for remote sessions")]
    RemoteTooOld,
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// What the server reported when the connection was accepted.
#[derive(Debug, Clone)]
pub struct Welcome {
    pub server_version: String,
    pub panes: Vec<PaneInfo>,
    pub workspaces: Vec<WorkspaceInfo>,
    pub profiles: Vec<String>,
    /// What happened while no client was attached, if this one ended that.
    pub away: Option<AwayDigest>,
}

pub struct Connection {
    reader: MsgReader,
    writer: MsgWriter,
}

/// Connects to a running server and performs the handshake.
pub async fn connect(
    socket: &Path,
    kind: ClientKind,
) -> Result<(Connection, Welcome), ClientError> {
    let (rd, wr) = open(socket).await?.into_split();
    let reader = MsgReader {
        io: Box::new(rd),
        child: None,
    };
    handshake(reader, MsgWriter(Box::new(wr)), kind).await
}

/// Says hello over an open transport, whatever carries it.
async fn handshake(
    reader: MsgReader,
    writer: MsgWriter,
    kind: ClientKind,
) -> Result<(Connection, Welcome), ClientError> {
    let mut conn = Connection { reader, writer };
    conn.send(&ClientMsg::Hello {
        protocol_version: PROTOCOL_VERSION,
        kind,
    })
    .await?;
    match conn.recv().await? {
        ServerMsg::Welcome {
            server_version,
            panes,
            workspaces,
            profiles,
            away,
        } => Ok((
            conn,
            Welcome {
                server_version,
                panes,
                workspaces,
                profiles,
                away,
            },
        )),
        ServerMsg::Error { message } => Err(ClientError::Rejected(message)),
        other => Err(ClientError::Protocol(format!("{other:?}"))),
    }
}

/// The process id of the server listening on `socket`, if the OS can tell.
/// Needs no handshake, so it works whatever protocol the server speaks.
pub async fn server_pid(socket: &Path) -> Result<Option<i32>, ClientError> {
    Ok(open(socket).await?.peer_cred()?.pid())
}

async fn open(socket: &Path) -> Result<UnixStream, ClientError> {
    UnixStream::connect(socket).await.map_err(|e| {
        if matches!(
            e.kind(),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
        ) {
            ClientError::NotRunning
        } else {
            e.into()
        }
    })
}

/// Connects, calling `start` to launch the daemon if none is running.
pub async fn connect_or_start(
    socket: &Path,
    kind: ClientKind,
    start: impl FnOnce() -> std::io::Result<()>,
) -> Result<(Connection, Welcome), ClientError> {
    match connect(socket, kind).await {
        Err(ClientError::NotRunning) => {}
        other => return other,
    }
    start().map_err(|e| ClientError::StartFailed(e.to_string()))?;
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        match connect(socket, kind).await {
            Err(ClientError::NotRunning) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(ClientError::NotRunning) => {
                return Err(ClientError::StartFailed(
                    "server did not start listening in time".to_owned(),
                ));
            }
            other => return other,
        }
    }
}

impl Connection {
    pub async fn send(&mut self, msg: &ClientMsg) -> Result<(), ClientError> {
        self.writer.send(msg).await
    }

    /// Receives the next message; a closed connection is an error.
    pub async fn recv(&mut self) -> Result<ServerMsg, ClientError> {
        self.reader.recv().await?.ok_or(ClientError::Closed)
    }

    /// Sends a request and waits for its reply (control connections).
    pub async fn request(&mut self, msg: &ClientMsg) -> Result<ServerMsg, ClientError> {
        self.send(msg).await?;
        self.recv().await
    }

    /// Splits into independent halves, so reading can run in its own task.
    pub fn into_split(self) -> (MsgReader, MsgWriter) {
        (self.reader, self.writer)
    }
}

pub struct MsgReader {
    io: Box<dyn AsyncRead + Send + Unpin>,
    /// The process carrying the connection, if there is one.
    #[expect(dead_code, reason = "held so it lives as long as the reader")]
    child: Option<tokio::process::Child>,
}

impl MsgReader {
    /// Returns `Ok(None)` when the server closed the connection.
    /// Not cancel-safe: don't use it as a `select!` branch.
    pub async fn recv(&mut self) -> Result<Option<ServerMsg>, ClientError> {
        Ok(read_msg(&mut self.io).await?)
    }
}

pub struct MsgWriter(Box<dyn AsyncWrite + Send + Unpin>);

impl MsgWriter {
    pub async fn send(&mut self, msg: &ClientMsg) -> Result<(), ClientError> {
        Ok(write_msg(&mut self.0, msg).await?)
    }
}

#[cfg(test)]
mod tests {
    use tokio::net::UnixListener;

    use super::*;

    #[tokio::test]
    async fn server_pid_is_the_listening_process() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let socket = dir.path().join("octo.sock");
        assert!(matches!(
            server_pid(&socket).await,
            Err(ClientError::NotRunning)
        ));

        let _listener = UnixListener::bind(&socket)?;

        assert_eq!(
            server_pid(&socket).await?,
            i32::try_from(std::process::id()).ok()
        );
        Ok(())
    }
}
