//! Accepting connections, and answering each one or streaming events to it.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use octo_protocol::now_ms;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;

use super::request::{Reject, read_request};
use super::response::{event_frame, events_head, refusal};
use super::routes::{Answer, answer};
use super::status::status_json;
use super::{Context, Gates, lock};

/// How long a connection has to send its request and take the response.
const TIMEOUT: Duration = Duration::from_secs(5);

/// How many connections are served at once; the rest wait to be accepted.
const MAX_CONNECTIONS: usize = 16;

/// How long a stream waits after an engine event, so a burst is one update.
const EVENT_DEBOUNCE: Duration = Duration::from_millis(250);

/// How often a stream rebuilds the status without an event: not everything
/// in it is announced.
const EVENT_REFRESH: Duration = Duration::from_secs(5);

/// How often a stream writes a comment, so a dead connection is noticed.
const EVENT_PING: Duration = Duration::from_secs(15);

/// How many event streams are open at once; they don't count as connections.
pub(super) const MAX_STREAMS: usize = 4;

pub(super) async fn accept(listener: TcpListener, context: Context) {
    let context = Arc::new(context);
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let streams = Arc::new(Semaphore::new(MAX_STREAMS));
    let mut connections = JoinSet::new();
    loop {
        // Fails only once the semaphore is closed, which never happens.
        let Ok(permit) = Arc::clone(&permits).acquire_owned().await else {
            return;
        };
        match listener.accept().await {
            Ok((stream, _)) => {
                let context = Arc::clone(&context);
                let streams = Arc::clone(&streams);
                connections.spawn(async move {
                    let served = serve(stream, permit, streams, &context);
                    if let Err(e) = served.await {
                        tracing::debug!("web connection ended: {e}");
                    }
                });
            }
            Err(e) => {
                tracing::warn!("web accept failed: {e}");
                // Running out of descriptors would otherwise spin here.
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        // Drops the finished ones.
        while connections.try_join_next().is_some() {}
    }
}

/// Answers the one request of a connection. A whole response has to be done
/// within [`TIMEOUT`]; an event stream gives up its connection `permit` for
/// one of `streams` and stays open.
async fn serve(
    mut stream: TcpStream,
    permit: OwnedSemaphorePermit,
    streams: Arc<Semaphore>,
    context: &Context,
) -> io::Result<()> {
    let answering = async {
        let response = match read_request(&mut stream).await? {
            Some((head, body)) => {
                match answer(context, &head, &body, now_ms()) {
                    Answer::Full(response) => response,
                    Answer::Git(job) => {
                        let engine = context.engine.clone();
                        // Goes on if the phone gives up or time runs out.
                        tokio::task::spawn_blocking(move || job.run(&engine))
                            .await
                            .unwrap_or_else(|_| refusal(500))
                    }
                    Answer::Events { cookie, gates } => match streams.try_acquire_owned() {
                        Ok(slot) => return Ok(Some((slot, cookie, gates))),
                        Err(_) => refusal(503),
                    },
                }
            }
            None => refusal(Reject::BadRequest.code()),
        };
        stream.write_all(&response).await?;
        stream.shutdown().await?;
        Ok::<_, io::Error>(None)
    };
    let events = tokio::time::timeout(TIMEOUT, answering)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out"))??;
    let Some((_slot, cookie, gates)) = events else {
        return Ok(());
    };
    drop(permit);
    tokio::time::timeout(TIMEOUT, stream.write_all(&events_head()))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "timed out"))??;
    stream_events(stream, context, &cookie, gates).await
}

/// Sends the status over `stream` whenever it changes, until the phone hangs
/// up, its device is revoked or the engine is gone.
pub(super) async fn stream_events<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    context: &Context,
    cookie: &str,
    gates: Gates,
) -> io::Result<()> {
    let (mut input, mut output) = tokio::io::split(stream);
    // Before the first snapshot, so no change falls between the two.
    let mut events = context.engine.subscribe();
    let start = tokio::time::Instant::now();
    let mut refresh = tokio::time::interval_at(start + EVENT_REFRESH, EVENT_REFRESH);
    let mut ping = tokio::time::interval_at(start + EVENT_PING, EVENT_PING);
    let mut sent = String::new();
    let mut pinging = false;
    let mut chunk = [0; 256];
    loop {
        if lock(&context.devices).check(cookie, now_ms()).is_none() {
            return Ok(());
        }
        let frame = if pinging {
            Some(b": ping\n\n".to_vec())
        } else {
            let body = status_json(
                &context.engine,
                gates.reply,
                gates.spawn,
                &context.quick,
                now_ms(),
            )
            .to_string();
            (body != sent).then(|| {
                sent = body;
                event_frame(&sent)
            })
        };
        if let Some(frame) = frame {
            let write = async {
                output.write_all(&frame).await?;
                output.flush().await
            };
            // A phone that stopped reading must not hold its place.
            tokio::time::timeout(TIMEOUT, write)
                .await
                .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
        }
        pinging = loop {
            tokio::select! {
                event = events.recv() => match event {
                    Ok(_) | Err(RecvError::Lagged(_)) => {
                        tokio::time::sleep(EVENT_DEBOUNCE).await;
                        // The rebuild covers whatever piled up meanwhile.
                        events = events.resubscribe();
                        break false;
                    }
                    Err(RecvError::Closed) => return Ok(()),
                },
                _ = refresh.tick() => break false,
                _ = ping.tick() => break true,
                // Hanging up frees the stream's place at once.
                read = input.read(&mut chunk) => {
                    if read? == 0 {
                        return Ok(());
                    }
                }
            }
        };
    }
}
