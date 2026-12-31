//! The client side of a session: says hello, keeps its token, receives the join snapshot.

use bytes::Bytes;

use super::snapshot::Reassembly;
use super::token::SessionToken;
use super::wire::ControlMessage;
use super::{BuildIdentity, PlayerId, Tick, check_control_channel, control_max_len};
use crate::{ChannelId, DisconnectReason, NetError, PeerId, Transport, TransportEvent};

/// The default largest join snapshot a client accepts: 64 MiB.
const DEFAULT_MAX_SNAPSHOT: usize = 64 << 20;

/// Client session settings.
#[derive(Clone, Debug)]
pub struct ClientConfig {
    /// The reserved reliable-ordered control channel (the server's must match).
    pub control: ChannelId,
    /// This build's identity, which the server checks.
    pub build: BuildIdentity,
    /// A token from an earlier session, to reclaim a held player slot.
    pub token: Option<SessionToken>,
    /// The largest join snapshot accepted, in bytes.
    pub max_snapshot_bytes: usize,
}

impl ClientConfig {
    /// Settings for a fresh join with a 64 MiB snapshot limit.
    #[must_use]
    pub fn new(control: ChannelId, build: BuildIdentity) -> Self {
        Self {
            control,
            build,
            token: None,
            max_snapshot_bytes: DEFAULT_MAX_SNAPSHOT,
        }
    }

    /// The same settings, rejoining with `token`.
    #[must_use]
    pub fn with_token(mut self, token: SessionToken) -> Self {
        self.token = Some(token);
        self
    }
}

/// Something a client session did since the last poll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientEvent {
    /// The server admitted this client.
    Welcomed {
        /// This client's player number.
        player: PlayerId,
        /// The token to keep for a reconnect.
        token: SessionToken,
        /// The server's tick when it admitted us.
        server_tick: Tick,
    },
    /// The full join snapshot arrived (opaque to the session layer).
    Snapshot {
        /// Its bytes.
        bytes: Bytes,
    },
    /// The server replaced the token; keep the new one (the old one no longer works).
    TokenRefreshed {
        /// The new token.
        token: SessionToken,
    },
    /// The server refused the join.
    Refused {
        /// Its reason.
        reason: String,
    },
    /// The connection to the server ended.
    Disconnected {
        /// Why.
        reason: DisconnectReason,
    },
    /// The server sent a message on a game channel.
    Message {
        /// The channel.
        channel: ChannelId,
        /// The bytes.
        bytes: Bytes,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClientState {
    Connecting,
    AwaitingWelcome { server: PeerId },
    Joined { server: PeerId, player: PlayerId },
    Leaving { server: PeerId },
    Closed,
}

/// A client session over a transport connected (or connecting) to one server.
#[derive(Debug)]
pub struct SessionClient<T: Transport> {
    transport: T,
    config: ClientConfig,
    state: ClientState,
    snapshot: Reassembly,
    events: Vec<ClientEvent>,
}

impl<T: Transport> SessionClient<T> {
    /// A client session; errors when the control channel is missing, unreliable or too small.
    pub fn new(transport: T, config: ClientConfig) -> Result<Self, NetError> {
        check_control_channel(&transport, config.control)?;
        control_max_len(&transport, config.control)?;
        if config.max_snapshot_bytes == 0 {
            return Err(NetError::Invalid(
                "the snapshot limit must be positive".into(),
            ));
        }
        let snapshot = Reassembly::new(config.max_snapshot_bytes);
        Ok(Self {
            transport,
            config,
            state: ClientState::Connecting,
            snapshot,
            events: Vec::new(),
        })
    }

    /// Processes transport events: sends the hello on connect and handles server replies.
    pub fn poll(&mut self) -> Vec<ClientEvent> {
        for event in self.transport.poll() {
            self.on_transport_event(event);
        }
        std::mem::take(&mut self.events)
    }

    /// Sends game bytes to the server once joined; the control channel is reserved.
    pub fn send(&mut self, channel: ChannelId, bytes: Bytes) -> Result<(), NetError> {
        if channel == self.config.control {
            return Err(NetError::Invalid(format!(
                "channel {channel:?} is reserved for session control"
            )));
        }
        let ClientState::Joined { server, .. } = self.state else {
            return Err(NetError::Invalid("the session isn't joined".into()));
        };
        self.transport.send(server, channel, bytes)
    }

    /// Leaves for good: the server frees the slot at once and won't hold it.
    pub fn leave(&mut self) -> Result<(), NetError> {
        match self.state {
            ClientState::Joined { server, .. } => {
                self.state = ClientState::Leaving { server };
                self.transport
                    .send(server, self.config.control, ControlMessage::Leave.encode())
            }
            ClientState::AwaitingWelcome { server } => {
                self.state = ClientState::Closed;
                self.transport.disconnect(server, "left")
            }
            _ => Err(NetError::Invalid("the session isn't active".into())),
        }
    }

    /// This client's player number, once welcomed.
    #[must_use]
    pub fn player(&self) -> Option<PlayerId> {
        match self.state {
            ClientState::Joined { player, .. } => Some(player),
            _ => None,
        }
    }

    /// The latest token, to keep for a reconnect.
    #[must_use]
    pub fn token(&self) -> Option<&SessionToken> {
        self.config.token.as_ref()
    }

    /// The underlying transport, read-only.
    #[must_use]
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// The underlying transport, to change how it behaves (sending through it bypasses the session).
    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    fn on_transport_event(&mut self, event: TransportEvent) {
        match event {
            TransportEvent::Connected { peer } => self.on_connected(peer),
            TransportEvent::Disconnected { peer, reason } => self.on_disconnected(peer, reason),
            TransportEvent::Message {
                peer,
                channel,
                bytes,
            } => {
                if Some(peer) != self.server() {
                    return;
                }
                if channel == self.config.control {
                    self.on_control(peer, &bytes);
                } else if matches!(self.state, ClientState::Joined { .. }) {
                    self.events.push(ClientEvent::Message { channel, bytes });
                }
            }
        }
    }

    fn on_connected(&mut self, peer: PeerId) {
        if self.state != ClientState::Connecting {
            tracing::debug!(?peer, "ignored a second connection");
            return;
        }
        self.state = ClientState::AwaitingWelcome { server: peer };
        let hello = ControlMessage::Hello {
            build: self.config.build.clone(),
            token: self.config.token.clone(),
        };
        if let Err(err) = self
            .transport
            .send(peer, self.config.control, hello.encode())
        {
            tracing::debug!(?peer, %err, "the session hello wasn't sent");
        }
    }

    fn on_disconnected(&mut self, peer: PeerId, reason: DisconnectReason) {
        if Some(peer) != self.server() {
            return;
        }
        self.state = ClientState::Closed;
        self.events.push(ClientEvent::Disconnected { reason });
    }

    fn on_control(&mut self, server: PeerId, bytes: &[u8]) {
        let message = match ControlMessage::decode(bytes) {
            Ok(message) => message,
            Err(err) => return self.fail(server, err.to_string()),
        };
        match (self.state, message) {
            (
                ClientState::AwaitingWelcome { .. },
                ControlMessage::Welcome {
                    player,
                    token,
                    server_tick,
                },
            ) => self.on_welcome(server, player, token, server_tick),
            (ClientState::AwaitingWelcome { .. }, ControlMessage::Refused { reason }) => {
                self.state = ClientState::Closed;
                self.disconnect_quietly(server, "refused");
                self.events.push(ClientEvent::Refused { reason });
            }
            (
                ClientState::Joined { .. },
                ControlMessage::SnapshotChunk {
                    index,
                    total,
                    payload,
                },
            ) => self.on_chunk(server, index, total, &payload),
            (ClientState::Joined { player, .. }, ControlMessage::TokenRefresh { token })
                if token.player() == player =>
            {
                self.config.token = Some(token.clone());
                self.events.push(ClientEvent::TokenRefreshed { token });
            }
            (ClientState::Leaving { .. } | ClientState::Closed, _) => {}
            _ => self.fail(server, "unexpected session message".into()),
        }
    }

    fn on_welcome(
        &mut self,
        server: PeerId,
        player: PlayerId,
        token: SessionToken,
        server_tick: Tick,
    ) {
        self.state = ClientState::Joined { server, player };
        self.config.token = Some(token.clone());
        self.events.push(ClientEvent::Welcomed {
            player,
            token,
            server_tick,
        });
    }

    fn on_chunk(&mut self, server: PeerId, index: u32, total: u32, payload: &[u8]) {
        match self.snapshot.push(index, total, payload) {
            Ok(Some(bytes)) => self.events.push(ClientEvent::Snapshot { bytes }),
            Ok(None) => {}
            Err(err) => self.fail(server, err.to_string()),
        }
    }

    /// Ends the session after a server protocol violation.
    fn fail(&mut self, server: PeerId, reason: String) {
        self.state = ClientState::Closed;
        self.disconnect_quietly(server, &reason);
        self.events.push(ClientEvent::Disconnected {
            reason: DisconnectReason::Failed(reason),
        });
    }

    fn server(&self) -> Option<PeerId> {
        match self.state {
            ClientState::AwaitingWelcome { server }
            | ClientState::Joined { server, .. }
            | ClientState::Leaving { server } => Some(server),
            ClientState::Connecting | ClientState::Closed => None,
        }
    }

    fn disconnect_quietly(&mut self, peer: PeerId, reason: &str) {
        if let Err(err) = self.transport.disconnect(peer, reason) {
            tracing::debug!(?peer, %err, "a session disconnect failed");
        }
    }
}
