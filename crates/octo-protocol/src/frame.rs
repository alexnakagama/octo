use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Largest accepted frame body, in bytes.
pub const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("encoding error: {0}")]
    Codec(#[from] postcard::Error),
    #[error("frame of {0} bytes exceeds the {MAX_FRAME_LEN} byte limit")]
    TooLarge(usize),
}

/// Writes one length-prefixed message and flushes.
pub async fn write_msg<W, M>(writer: &mut W, msg: &M) -> Result<(), FrameError>
where
    W: AsyncWrite + Unpin,
    M: Serialize,
{
    let body = postcard::to_stdvec(msg)?;
    if body.len() > MAX_FRAME_LEN {
        return Err(FrameError::TooLarge(body.len()));
    }
    let len = u32::try_from(body.len()).map_err(|_| FrameError::TooLarge(body.len()))?;
    writer.write_all(&len.to_be_bytes()).await?;
    writer.write_all(&body).await?;
    writer.flush().await?;
    Ok(())
}

/// Reads one message. Returns `Ok(None)` on a clean end of stream between
/// frames.
///
/// Not cancel-safe: run it in a dedicated task, never as a `select!` branch.
pub async fn read_msg<R, M>(reader: &mut R) -> Result<Option<M>, FrameError>
where
    R: AsyncRead + Unpin,
    M: DeserializeOwned,
{
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_FRAME_LEN {
        return Err(FrameError::TooLarge(len));
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).await?;
    Ok(Some(postcard::from_bytes(&body)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CatchUp, ClientMsg, PaneId, PaneSize, RepoInfo, ServerMsg, Size};

    #[tokio::test]
    async fn round_trips_messages() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        let sent = vec![
            ServerMsg::Output {
                pane: PaneId(3),
                seq: 42,
                data: b"hello\x1b[0m".to_vec(),
            },
            ServerMsg::Snapshot {
                pane: PaneId(1),
                seq: 0,
                size: Size { rows: 10, cols: 20 },
                data: Vec::new(),
            },
        ];
        for m in &sent {
            write_msg(&mut a, m).await.unwrap();
        }
        drop(a);
        for m in &sent {
            let got: ServerMsg = read_msg(&mut b).await.unwrap().unwrap();
            assert_eq!(&got, m);
        }
        let end: Option<ServerMsg> = read_msg(&mut b).await.unwrap();
        assert!(end.is_none());

        let (mut a, mut b) = tokio::io::duplex(1024);
        let resize = ClientMsg::Resize {
            default: Size { rows: 24, cols: 80 },
            panes: vec![PaneSize {
                pane: PaneId(2),
                size: Size { rows: 10, cols: 40 },
            }],
        };
        write_msg(&mut a, &resize).await.unwrap();
        let got: ClientMsg = read_msg(&mut b).await.unwrap().unwrap();
        assert_eq!(got, resize);

        let (mut a, mut b) = tokio::io::duplex(1024);
        let ask = ClientMsg::GithubInfo { cwd: "/r".into() };
        write_msg(&mut a, &ask).await.unwrap();
        let got: ClientMsg = read_msg(&mut b).await.unwrap().unwrap();
        assert_eq!(got, ask);
        let reply = ServerMsg::RepoInfo {
            cwd: "/r".into(),
            info: RepoInfo {
                repo: true,
                branch: Some("main".into()),
                changed: 3,
                git_missing: false,
                missing_profiles: vec!["codex".into()],
            },
        };
        write_msg(&mut a, &reply).await.unwrap();
        let got: ServerMsg = read_msg(&mut b).await.unwrap().unwrap();
        assert_eq!(got, reply);

        let (mut a, mut b) = tokio::io::duplex(1024);
        let ask = ClientMsg::CatchUp { pane: PaneId(2) };
        write_msg(&mut a, &ask).await.unwrap();
        let got: ClientMsg = read_msg(&mut b).await.unwrap().unwrap();
        assert_eq!(got, ask);
        let reply = ServerMsg::CatchUp {
            pane: PaneId(2),
            catch_up: CatchUp {
                prompt: Some("fix it".into()),
                message: None,
                commands: 3,
                files: vec!["a.rs".into()],
                total_files: 1,
            },
        };
        write_msg(&mut a, &reply).await.unwrap();
        let got: ServerMsg = read_msg(&mut b).await.unwrap().unwrap();
        assert_eq!(got, reply);
    }

    #[tokio::test]
    async fn rejects_oversized_frames() {
        let (mut a, mut b) = tokio::io::duplex(64);
        let len = (MAX_FRAME_LEN as u32 + 1).to_be_bytes();
        tokio::io::AsyncWriteExt::write_all(&mut a, &len)
            .await
            .unwrap();
        let res: Result<Option<ClientMsg>, _> = read_msg(&mut b).await;
        assert!(matches!(res, Err(FrameError::TooLarge(_))));
    }
}
