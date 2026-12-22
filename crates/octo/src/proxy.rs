//! `octo proxy`: run over ssh by `octo --host` on another machine. It prints a
//! one-line preamble, then copies bytes between stdio and the daemon's socket.

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;

/// How long to wait for a freshly started daemon to accept connections.
const START_TIMEOUT: Duration = Duration::from_secs(3);

/// The `start` of a proxy that was not asked to launch a daemon.
pub fn no_start() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Serves stdio until either side closes. Stdin may still be open then, with a
/// thread blocked reading it, so the caller must not wait for that thread.
pub async fn run(socket: &Path, start: impl FnOnce() -> io::Result<()>) -> Result<()> {
    serve(socket, start, tokio::io::stdin(), tokio::io::stdout()).await
}

async fn serve(
    socket: &Path,
    start: impl FnOnce() -> io::Result<()>,
    mut input: impl AsyncRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> Result<()> {
    let opened = open(socket, start).await;
    let status = match &opened {
        Ok(Some(_)) => format!(
            "ok {} {}",
            env!("CARGO_PKG_VERSION"),
            one_line(&std::env::var("HOME").unwrap_or_default())
        ),
        Ok(None) => "not-running".to_owned(),
        Err(e) => format!("error {}", one_line(&e.to_string())),
    };
    output
        .write_all(format!("octo-proxy/1 {status}\n").as_bytes())
        .await?;
    output.flush().await?;
    // The client learns of a failure from the preamble.
    let Ok(Some(stream)) = opened else {
        return Ok(());
    };
    let (mut from_daemon, mut to_daemon) = stream.into_split();
    tokio::select! {
        copied = tokio::io::copy(&mut input, &mut to_daemon) => copied?,
        copied = tokio::io::copy(&mut from_daemon, &mut output) => copied?,
    };
    Ok(())
}

/// Connects to the daemon, launching one with `start` if none is running.
/// `None` means none is running and `start` is [`no_start`].
async fn open(
    socket: &Path,
    start: impl FnOnce() -> io::Result<()>,
) -> io::Result<Option<UnixStream>> {
    if let Some(stream) = try_open(socket).await? {
        return Ok(Some(stream));
    }
    match start() {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => return Ok(None),
        started => started?,
    }
    let deadline = Instant::now() + START_TIMEOUT;
    while Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
        if let Some(stream) = try_open(socket).await? {
            return Ok(Some(stream));
        }
    }
    Err(io::Error::other("server did not start listening in time"))
}

/// `None` if nothing is listening on `socket`.
async fn try_open(socket: &Path) -> io::Result<Option<UnixStream>> {
    match UnixStream::connect(socket).await {
        Ok(stream) => Ok(Some(stream)),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// The preamble ends at the first newline, so its values must not have one.
fn one_line(value: &str) -> String {
    value.replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader, DuplexStream};
    use tokio::net::UnixListener;

    use super::*;

    type TestResult = Result<(), Box<dyn Error>>;

    /// A proxy running over in-memory pipes: its task, stdin and stdout.
    fn spawn_proxy(
        socket: &Path,
        start: impl FnOnce() -> io::Result<()> + Send + 'static,
    ) -> (
        tokio::task::JoinHandle<Result<()>>,
        DuplexStream,
        BufReader<DuplexStream>,
    ) {
        let (stdin, input) = tokio::io::duplex(1024);
        let (output, stdout) = tokio::io::duplex(1024);
        let socket = socket.to_owned();
        let task = tokio::spawn(async move { serve(&socket, start, input, output).await });
        (task, stdin, BufReader::new(stdout))
    }

    async fn line(stdout: &mut BufReader<DuplexStream>) -> io::Result<String> {
        let mut line = String::new();
        stdout.read_line(&mut line).await?;
        Ok(line)
    }

    #[tokio::test]
    async fn copies_both_ways_and_ends_when_the_daemon_closes() -> TestResult {
        let dir = tempfile::tempdir()?;
        let socket = dir.path().join("octo.sock");
        let listener = UnixListener::bind(&socket)?;
        let (task, mut stdin, mut stdout) = spawn_proxy(&socket, no_start);
        let (mut daemon, _) = listener.accept().await?;

        let preamble = line(&mut stdout).await?;
        let ok = format!("octo-proxy/1 ok {} ", env!("CARGO_PKG_VERSION"));
        assert!(preamble.starts_with(&ok), "{preamble:?}");

        stdin.write_all(b"ping").await?;
        let mut buf = [0; 4];
        daemon.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"ping");
        daemon.write_all(b"pong").await?;
        stdout.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"pong");

        // Stdin is still open here.
        drop(daemon);
        task.await??;
        Ok(())
    }

    #[tokio::test]
    async fn ends_when_stdin_closes() -> TestResult {
        let dir = tempfile::tempdir()?;
        let socket = dir.path().join("octo.sock");
        let listener = UnixListener::bind(&socket)?;
        let (task, stdin, _stdout) = spawn_proxy(&socket, no_start);
        let (mut daemon, _) = listener.accept().await?;

        drop(stdin);
        task.await??;
        assert_eq!(daemon.read(&mut [0; 1]).await?, 0);
        Ok(())
    }

    #[tokio::test]
    async fn says_when_no_daemon_is_running() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (task, _stdin, mut stdout) = spawn_proxy(&dir.path().join("octo.sock"), no_start);
        assert_eq!(line(&mut stdout).await?, "octo-proxy/1 not-running\n");
        task.await??;
        Ok(())
    }

    #[tokio::test]
    async fn starts_a_daemon_when_asked() -> TestResult {
        let dir = tempfile::tempdir()?;
        let socket = dir.path().join("octo.sock");
        let path = socket.clone();
        let (listening, listener) = std::sync::mpsc::channel();
        let (_task, _stdin, mut stdout) = spawn_proxy(&socket, move || {
            let listener = UnixListener::bind(path)?;
            listening.send(listener).map_err(io::Error::other)
        });
        assert!(line(&mut stdout).await?.starts_with("octo-proxy/1 ok "));
        listener.try_recv()?;
        Ok(())
    }

    #[tokio::test]
    async fn reports_a_failed_start_on_one_line() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (task, _stdin, mut stdout) = spawn_proxy(&dir.path().join("octo.sock"), || {
            Err(io::Error::other("no\nluck"))
        });
        assert_eq!(line(&mut stdout).await?, "octo-proxy/1 error no luck\n");
        task.await??;
        Ok(())
    }
}
