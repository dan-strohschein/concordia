//! The QUIC `Transport` over quinn and rustls (M22 22.1a).
//!
//! Reliable ordered channels are one long-lived unidirectional stream per channel per direction,
//! carrying a channel-id byte and then 4-byte length-prefixed frames (RFC 9000). Unreliable
//! channels are datagrams prefixed with the channel id (RFC 9221). TLS 1.3 always (RFC 9001);
//! the server makes a self-signed development certificate and clients pin exactly it.
//!
//! quinn runs on a tokio runtime the transport owns; `send`, `poll` and `disconnect` only touch
//! unbounded channels, so they never block the simulation tick.

mod config;
mod pin;
mod tls;
mod worker;

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use bytes::Bytes;
use quinn::{Endpoint, VarInt};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

pub(crate) use crate::channels::check_reason;
pub use crate::channels::{
    ChannelTable, DEFAULT_MAX_RELIABLE_LEN, MAX_REASON_LEN, MAX_RELIABLE_LEN, MAX_UNRELIABLE_LEN,
};
pub use config::{
    DEFAULT_IDLE_TIMEOUT, DEFAULT_KEEP_ALIVE, MAX_IDLE_TIMEOUT, MAX_KEEP_ALIVE, MIN_IDLE_TIMEOUT,
    MIN_KEEP_ALIVE, QuicConfig, QuicConfigBuilder,
};
pub use pin::CertificatePin;

use crate::{ChannelId, Delivery, DisconnectReason, NetError, PeerId, Transport, TransportEvent};
use worker::{Internal, PeerCommand, Shared};

/// How long dropping a transport waits for close frames to leave.
const SHUTDOWN_GRACE: Duration = Duration::from_millis(100);
/// Worker threads on the transport's own runtime.
const RUNTIME_THREADS: usize = 2;

/// A QUIC [`Transport`]: a server accepting many peers, or a client with one (the server).
pub struct QuicTransport {
    channels: ChannelTable,
    events: UnboundedReceiver<Internal>,
    peers: HashMap<PeerId, UnboundedSender<PeerCommand>>,
    dialing: Option<PeerId>,
    pending: Vec<TransportEvent>,
    endpoint: Endpoint,
    runtime: Option<Runtime>,
}

impl QuicTransport {
    /// Listens on `bind` with a fresh development certificate; returns the pin clients need.
    pub fn server(
        config: &QuicConfig,
        bind: SocketAddr,
    ) -> Result<(Self, CertificatePin), NetError> {
        let (server_config, pin) = tls::server_config(config)?;
        let runtime = build_runtime()?;
        let endpoint = {
            let _context = runtime.enter();
            Endpoint::server(server_config, bind)
                .map_err(|e| NetError::Transport(format!("binding {bind}: {e}")))?
        };
        let (shared, events) = Shared::new(config.channels().clone());
        runtime.spawn(worker::accept_loop(endpoint.clone(), shared));
        Ok((Self::new(config, events, endpoint, runtime, None), pin))
    }

    /// Dials `server`, trusting only `pin`; the result arrives as `Connected` or `Disconnected`.
    pub fn client(
        config: &QuicConfig,
        server: SocketAddr,
        pin: CertificatePin,
    ) -> Result<Self, NetError> {
        check_server_addr(server)?;
        let client_config = tls::client_config(config, pin)?;
        let runtime = build_runtime()?;
        let mut endpoint = {
            let _context = runtime.enter();
            Endpoint::client(any_local(server))
                .map_err(|e| NetError::Transport(format!("binding a client socket: {e}")))?
        };
        endpoint.set_default_client_config(client_config);
        let (shared, events) = Shared::new(config.channels().clone());
        let peer = shared.next_peer();
        runtime.spawn(worker::dial(endpoint.clone(), server, peer, shared));
        Ok(Self::new(config, events, endpoint, runtime, Some(peer)))
    }

    /// Assembles the synchronous side.
    fn new(
        config: &QuicConfig,
        events: UnboundedReceiver<Internal>,
        endpoint: Endpoint,
        runtime: Runtime,
        dialing: Option<PeerId>,
    ) -> Self {
        Self {
            channels: config.channels().clone(),
            events,
            peers: HashMap::new(),
            dialing,
            pending: Vec::new(),
            endpoint,
            runtime: Some(runtime),
        }
    }

    /// The local socket address (the real port when bound to port 0).
    pub fn local_addr(&self) -> Result<SocketAddr, NetError> {
        self.endpoint
            .local_addr()
            .map_err(|e| NetError::Transport(format!("local address: {e}")))
    }

    /// The connected peers, in id order, as of the last poll.
    pub fn peers(&self) -> Vec<PeerId> {
        let mut peers: Vec<PeerId> = self.peers.keys().copied().collect();
        peers.sort_unstable();
        peers
    }

    /// The channel table this transport was built with.
    pub fn channels(&self) -> &ChannelTable {
        &self.channels
    }

    /// Moves everything the async side reported into `pending`.
    fn drain(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.apply(event);
        }
    }

    /// Updates peer state for one report and queues the public event, if any.
    fn apply(&mut self, event: Internal) {
        match event {
            Internal::Connected { peer, commands } => self.on_connected(peer, commands),
            Internal::Lost { peer, reason } => self.on_lost(peer, reason),
            Internal::Message {
                peer,
                channel,
                bytes,
            } => self.on_message(peer, channel, bytes),
        }
    }

    /// Records a new peer.
    fn on_connected(&mut self, peer: PeerId, commands: UnboundedSender<PeerCommand>) {
        if self.dialing == Some(peer) {
            self.dialing = None;
        }
        self.peers.insert(peer, commands);
        self.pending.push(TransportEvent::Connected { peer });
    }

    /// Forgets a peer (or a failed dial); a peer already disconnected locally stays silent.
    fn on_lost(&mut self, peer: PeerId, reason: DisconnectReason) {
        let was_dialing = self.dialing == Some(peer);
        if was_dialing {
            self.dialing = None;
        }
        if self.peers.remove(&peer).is_some() || was_dialing {
            self.pending
                .push(TransportEvent::Disconnected { peer, reason });
        }
    }

    /// Queues a message from a current peer; late messages from a gone peer are dropped.
    fn on_message(&mut self, peer: PeerId, channel: ChannelId, bytes: Bytes) {
        if self.peers.contains_key(&peer) {
            self.pending.push(TransportEvent::Message {
                peer,
                channel,
                bytes,
            });
        }
    }
}

impl Transport for QuicTransport {
    fn send(&mut self, peer: PeerId, channel: ChannelId, bytes: Bytes) -> Result<(), NetError> {
        let delivery = self.channels.check(channel, bytes.len())?;
        let commands = self.peers.get(&peer).ok_or(NetError::UnknownPeer(peer))?;
        commands
            .send(PeerCommand::Send {
                channel,
                delivery,
                bytes,
            })
            .map_err(|_| NetError::UnknownPeer(peer))
    }

    fn poll(&mut self) -> Vec<TransportEvent> {
        self.drain();
        std::mem::take(&mut self.pending)
    }

    fn disconnect(&mut self, peer: PeerId, reason: &str) -> Result<(), NetError> {
        check_reason(reason)?;
        self.drain();
        let commands = self
            .peers
            .remove(&peer)
            .ok_or(NetError::UnknownPeer(peer))?;
        let _ = commands.send(PeerCommand::Close(reason.to_owned()));
        self.pending.push(TransportEvent::Disconnected {
            peer,
            reason: DisconnectReason::Local,
        });
        Ok(())
    }

    fn delivery(&self, channel: ChannelId) -> Option<Delivery> {
        self.channels.delivery(channel)
    }

    fn max_message_len(&self, channel: ChannelId) -> Option<usize> {
        self.channels.max_message_len(channel)
    }
}

impl Drop for QuicTransport {
    fn drop(&mut self) {
        self.endpoint
            .close(VarInt::from_u32(0), b"transport shut down");
        let Some(runtime) = self.runtime.take() else {
            return;
        };
        if tokio::runtime::Handle::try_current().is_err() {
            let endpoint = self.endpoint.clone();
            runtime.block_on(async move {
                let _ = tokio::time::timeout(SHUTDOWN_GRACE, endpoint.wait_idle()).await;
            });
        }
        runtime.shutdown_background();
    }
}

impl std::fmt::Debug for QuicTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuicTransport")
            .field("local_addr", &self.endpoint.local_addr().ok())
            .field("peers", &self.peers())
            .field("dialing", &self.dialing)
            .finish_non_exhaustive()
    }
}

/// The transport's own multi-threaded tokio runtime.
fn build_runtime() -> Result<Runtime, NetError> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(RUNTIME_THREADS)
        .thread_name("concordia-net-quic")
        .enable_all()
        .build()
        .map_err(|e| NetError::Transport(format!("starting the QUIC runtime: {e}")))
}

/// Errors unless `server` is a dialable address (a real IP and a non-zero port).
fn check_server_addr(server: SocketAddr) -> Result<(), NetError> {
    if server.port() == 0 || server.ip().is_unspecified() {
        return Err(NetError::Invalid(format!(
            "cannot dial {server}: the server address needs a specific IP and a non-zero port"
        )));
    }
    Ok(())
}

/// An ephemeral local address in the same family as `server`.
fn any_local(server: SocketAddr) -> SocketAddr {
    let ip = match server.ip() {
        IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    SocketAddr::new(ip, 0)
}
