//! The async side of the QUIC transport: accept or dial, then per-connection tasks that move
//! messages between quinn and the synchronous transport over unbounded channels.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use quinn::{
    Connection, ConnectionError, Endpoint, Incoming, ReadExactError, RecvStream, SendStream, VarInt,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::ChannelTable;
use super::pin::DEV_SERVER_NAME;
use crate::{ChannelId, Delivery, DisconnectReason, PeerId};

/// The application close code for a normal close.
const CLOSE_NORMAL: u32 = 0;
/// The application close code for a peer that broke the framing rules.
const CLOSE_PROTOCOL: u32 = 1;

/// What the async side tells the synchronous transport.
pub(super) enum Internal {
    /// A connection is up; commands for it go to `commands`.
    Connected {
        peer: PeerId,
        commands: UnboundedSender<PeerCommand>,
    },
    /// A connection (or a dial) ended.
    Lost {
        peer: PeerId,
        reason: DisconnectReason,
    },
    /// A message arrived.
    Message {
        peer: PeerId,
        channel: ChannelId,
        bytes: Bytes,
    },
}

/// What the synchronous transport tells one connection.
pub(super) enum PeerCommand {
    /// Send one message, already validated against the channel table.
    Send {
        channel: ChannelId,
        delivery: Delivery,
        bytes: Bytes,
    },
    /// Close the connection with this reason.
    Close(String),
}

/// State every task of one transport shares.
pub(super) struct Shared {
    channels: ChannelTable,
    events: UnboundedSender<Internal>,
    next_peer: AtomicU64,
}

impl Shared {
    /// Shared state over `channels`, and the receiver the synchronous side polls.
    pub fn new(channels: ChannelTable) -> (Arc<Self>, UnboundedReceiver<Internal>) {
        let (events, receiver) = unbounded_channel();
        let shared = Self {
            channels,
            events,
            next_peer: AtomicU64::new(1),
        };
        (Arc::new(shared), receiver)
    }

    /// The next peer id; monotonic and never reused.
    pub fn next_peer(&self) -> PeerId {
        PeerId(self.next_peer.fetch_add(1, Ordering::Relaxed))
    }

    /// Reports to the synchronous side; a dropped transport just discards it.
    fn emit(&self, event: Internal) {
        let _ = self.events.send(event);
    }
}

/// Maps quinn's close cause to the transport's reason.
fn reason_of(error: ConnectionError) -> DisconnectReason {
    match error {
        ConnectionError::TimedOut => DisconnectReason::TimedOut,
        ConnectionError::LocallyClosed => DisconnectReason::Local,
        ConnectionError::ApplicationClosed(close) => {
            DisconnectReason::Remote(String::from_utf8_lossy(&close.reason).into_owned())
        }
        other => DisconnectReason::Failed(other.to_string()),
    }
}

/// Accepts connections until the endpoint closes, each with a fresh peer id.
pub(super) async fn accept_loop(endpoint: Endpoint, shared: Arc<Shared>) {
    while let Some(incoming) = endpoint.accept().await {
        tokio::spawn(accept_one(incoming, Arc::clone(&shared)));
    }
}

/// Finishes one handshake and runs the connection.
async fn accept_one(incoming: Incoming, shared: Arc<Shared>) {
    match incoming.await {
        Ok(conn) => {
            let peer = shared.next_peer();
            run_connection(conn, peer, shared).await;
        }
        Err(error) => tracing::debug!(%error, "an incoming QUIC handshake failed"),
    }
}

/// Dials the server as `peer` and runs the connection; a failed dial reports `Lost`.
pub(super) async fn dial(
    endpoint: Endpoint,
    server: SocketAddr,
    peer: PeerId,
    shared: Arc<Shared>,
) {
    let connecting = match endpoint.connect(server, DEV_SERVER_NAME) {
        Ok(connecting) => connecting,
        Err(error) => {
            let reason = DisconnectReason::Failed(format!("connect: {error}"));
            shared.emit(Internal::Lost { peer, reason });
            return;
        }
    };
    match connecting.await {
        Ok(conn) => run_connection(conn, peer, shared).await,
        Err(error) => shared.emit(Internal::Lost {
            peer,
            reason: reason_of(error),
        }),
    }
}

/// Announces the connection, starts its readers, serves commands until it ends, reports why.
async fn run_connection(conn: Connection, peer: PeerId, shared: Arc<Shared>) {
    let (commands, receiver) = unbounded_channel();
    shared.emit(Internal::Connected { peer, commands });
    tokio::spawn(read_streams(conn.clone(), peer, Arc::clone(&shared)));
    tokio::spawn(read_datagrams(conn.clone(), peer, Arc::clone(&shared)));
    let reason = serve_commands(&conn, receiver).await;
    shared.emit(Internal::Lost { peer, reason });
}

/// Runs commands until the connection closes or the transport drops its handle.
async fn serve_commands(
    conn: &Connection,
    mut commands: UnboundedReceiver<PeerCommand>,
) -> DisconnectReason {
    let mut writers = HashMap::new();
    loop {
        tokio::select! {
            error = conn.closed() => return reason_of(error),
            command = commands.recv() => match command {
                Some(PeerCommand::Send { channel, delivery, bytes }) => {
                    send_message(conn, &mut writers, channel, delivery, bytes);
                }
                Some(PeerCommand::Close(reason)) => return close(conn, &reason),
                None => return close(conn, "transport dropped"),
            },
        }
    }
}

/// Closes the connection with `reason`.
fn close(conn: &Connection, reason: &str) -> DisconnectReason {
    conn.close(VarInt::from_u32(CLOSE_NORMAL), reason.as_bytes());
    DisconnectReason::Local
}

/// Sends one message: a datagram, or a frame on the channel's stream (opened on first use).
fn send_message(
    conn: &Connection,
    writers: &mut HashMap<ChannelId, UnboundedSender<Bytes>>,
    channel: ChannelId,
    delivery: Delivery,
    bytes: Bytes,
) {
    match delivery {
        Delivery::Unreliable => send_datagram(conn, channel, &bytes),
        Delivery::ReliableOrdered => {
            let writer = writers
                .entry(channel)
                .or_insert_with(|| spawn_stream_writer(conn.clone(), channel));
            let _ = writer.send(bytes);
        }
    }
}

/// Sends `bytes` as one datagram prefixed with its channel id (RFC 9221); failures just drop it.
fn send_datagram(conn: &Connection, channel: ChannelId, bytes: &[u8]) {
    let mut datagram = Vec::with_capacity(bytes.len() + 1);
    datagram.push(channel.0);
    datagram.extend_from_slice(bytes);
    if let Err(error) = conn.send_datagram(Bytes::from(datagram)) {
        tracing::debug!(%error, ?channel, "dropped an unreliable message");
    }
}

/// Starts the task that owns `channel`'s outgoing stream.
fn spawn_stream_writer(conn: Connection, channel: ChannelId) -> UnboundedSender<Bytes> {
    let (sender, receiver) = unbounded_channel();
    tokio::spawn(write_stream(conn, channel, receiver));
    sender
}

/// Opens one unidirectional stream, writes the channel id, then length-prefixed frames in order.
async fn write_stream(
    conn: Connection,
    channel: ChannelId,
    mut messages: UnboundedReceiver<Bytes>,
) {
    let Ok(mut stream) = conn.open_uni().await else {
        return;
    };
    if stream.write_all(&[channel.0]).await.is_err() {
        return;
    }
    while let Some(bytes) = messages.recv().await {
        if write_frame(&mut stream, &bytes).await.is_err() {
            return;
        }
    }
    let _ = stream.finish();
}

/// Writes a 4-byte big-endian length and then the bytes.
async fn write_frame(stream: &mut SendStream, bytes: &[u8]) -> io::Result<()> {
    let len = u32::try_from(bytes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame over 4 GiB"))?;
    stream.write_all(&len.to_be_bytes()).await?;
    stream.write_all(bytes).await?;
    Ok(())
}

/// Accepts the peer's streams (one per reliable channel) and reads each in its own task.
async fn read_streams(conn: Connection, peer: PeerId, shared: Arc<Shared>) {
    while let Ok(stream) = conn.accept_uni().await {
        tokio::spawn(read_stream(conn.clone(), stream, peer, Arc::clone(&shared)));
    }
}

/// Why reading a stream stopped early.
enum StreamFault {
    /// The stream or connection went away.
    Lost,
    /// The peer broke the framing rules.
    Protocol(String),
}

/// Reads one stream to its end; a framing violation closes the connection.
async fn read_stream(conn: Connection, mut stream: RecvStream, peer: PeerId, shared: Arc<Shared>) {
    if let Err(StreamFault::Protocol(why)) = read_frames(&mut stream, peer, &shared).await {
        tracing::debug!(?peer, %why, "closing a connection that broke the framing");
        conn.close(VarInt::from_u32(CLOSE_PROTOCOL), why.as_bytes());
    }
}

/// Reads the channel header, then emits each frame as a message.
async fn read_frames(
    stream: &mut RecvStream,
    peer: PeerId,
    shared: &Shared,
) -> Result<(), StreamFault> {
    let channel = read_header(stream, &shared.channels).await?;
    let max = shared.channels.max_len_of(Delivery::ReliableOrdered);
    while let Some(len) = read_len(stream).await? {
        if len > max {
            return Err(StreamFault::Protocol(format!(
                "a {len}-byte frame exceeds the {max}-byte cap"
            )));
        }
        let mut body = vec![0; len];
        stream
            .read_exact(&mut body)
            .await
            .map_err(|_| StreamFault::Lost)?;
        shared.emit(Internal::Message {
            peer,
            channel,
            bytes: Bytes::from(body),
        });
    }
    Ok(())
}

/// Reads the stream's channel id and checks it names a reliable channel.
async fn read_header(
    stream: &mut RecvStream,
    channels: &ChannelTable,
) -> Result<ChannelId, StreamFault> {
    let mut id = [0u8; 1];
    stream
        .read_exact(&mut id)
        .await
        .map_err(|_| StreamFault::Lost)?;
    let channel = ChannelId(id[0]);
    match channels.delivery(channel) {
        Some(Delivery::ReliableOrdered) => Ok(channel),
        _ => Err(StreamFault::Protocol(format!(
            "a stream for non-reliable channel {channel:?}"
        ))),
    }
}

/// Reads a frame length; `None` when the stream ended cleanly between frames.
async fn read_len(stream: &mut RecvStream) -> Result<Option<usize>, StreamFault> {
    let mut len = [0u8; 4];
    match stream.read_exact(&mut len).await {
        Ok(()) => usize::try_from(u32::from_be_bytes(len))
            .map(Some)
            .map_err(|_| StreamFault::Protocol("frame length overflows".into())),
        Err(ReadExactError::FinishedEarly(0)) => Ok(None),
        Err(ReadExactError::FinishedEarly(_)) => {
            Err(StreamFault::Protocol("a truncated frame length".into()))
        }
        Err(ReadExactError::ReadError(_)) => Err(StreamFault::Lost),
    }
}

/// Reads datagrams until the connection ends, emitting the well-formed ones.
async fn read_datagrams(conn: Connection, peer: PeerId, shared: Arc<Shared>) {
    while let Ok(datagram) = conn.read_datagram().await {
        if let Some((channel, bytes)) = parse_datagram(&shared.channels, datagram) {
            shared.emit(Internal::Message {
                peer,
                channel,
                bytes,
            });
        }
    }
}

/// Splits a datagram into its channel and body; `None` (dropped) if malformed.
fn parse_datagram(channels: &ChannelTable, mut datagram: Bytes) -> Option<(ChannelId, Bytes)> {
    let first = *datagram.first()?;
    let channel = ChannelId(first);
    let body = datagram.split_off(1);
    let fits = body.len() <= channels.max_len_of(Delivery::Unreliable);
    (channels.delivery(channel) == Some(Delivery::Unreliable) && fits).then_some((channel, body))
}
