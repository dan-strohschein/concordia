//! The server side of a session: admits players, issues tokens, holds dropped slots.

use std::collections::BTreeMap;

use bytes::Bytes;

use super::token::{ServerSecret, SessionToken};
use super::wire::ControlMessage;
use super::{
    BuildIdentity, PlayerCap, PlayerId, Tick, Ticks, check_control_channel, control_max_len,
    snapshot,
};
use crate::{ChannelId, DisconnectReason, NetError, PeerId, Transport, TransportEvent};

/// Server session settings; spans are in caller ticks (the defaults assume 60 ticks a second).
#[derive(Clone, Debug)]
pub struct ServerConfig {
    /// The reserved reliable-ordered control channel.
    pub control: ChannelId,
    /// The build every client must match.
    pub build: BuildIdentity,
    /// The most players at once, counting slots held for a reconnect.
    pub max_players: PlayerCap,
    /// How long a dropped player's slot is held for a reconnect.
    pub grace: Ticks,
    /// How long a token stays valid; connected players get a fresh one at half-life.
    pub token_lifetime: Ticks,
    /// How long a new peer may take to send its hello.
    pub hello_timeout: Ticks,
    /// How long a refused peer stays connected so the refusal can arrive.
    pub refuse_linger: Ticks,
}

impl ServerConfig {
    /// Settings with default spans: 30 s grace, 1 h tokens, 10 s hello timeout, 0.5 s linger.
    #[must_use]
    pub fn new(control: ChannelId, build: BuildIdentity, max_players: PlayerCap) -> Self {
        Self {
            control,
            build,
            max_players,
            grace: Ticks(30 * 60),
            token_lifetime: Ticks(60 * 60 * 60),
            hello_timeout: Ticks(10 * 60),
            refuse_linger: Ticks(30),
        }
    }

    fn validate(&self) -> Result<(), NetError> {
        if self.token_lifetime.get() / 2 < self.grace.get() {
            return Err(NetError::Invalid(format!(
                "the token lifetime ({} ticks) must be at least twice the grace period ({} ticks)",
                self.token_lifetime.get(),
                self.grace.get()
            )));
        }
        Ok(())
    }
}

/// Why a player left for good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeaveReason {
    /// The client sent a graceful leave.
    Left,
    /// The player dropped and didn't reconnect within the grace period.
    GraceExpired,
    /// The server removed the player (a protocol violation or a kick), with why.
    Kicked(String),
}

/// Something a server session did since the last poll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerEvent {
    /// A new player joined; attach a full snapshot with [`SessionServer::send_snapshot`].
    Joined {
        /// The player's number.
        player: PlayerId,
        /// Its transport peer.
        peer: PeerId,
    },
    /// A dropped player reclaimed its slot with its token; it also needs a full snapshot.
    Reconnected {
        /// The player's number (unchanged).
        player: PlayerId,
        /// Its new transport peer.
        peer: PeerId,
    },
    /// A player's connection dropped; its slot is held for the grace period.
    Dropped {
        /// The player.
        player: PlayerId,
        /// Why the transport dropped it.
        reason: DisconnectReason,
    },
    /// A player left for good and its slot is free.
    Left {
        /// The player.
        player: PlayerId,
        /// Why.
        reason: LeaveReason,
    },
    /// A peer's join was refused.
    Refused {
        /// The peer.
        peer: PeerId,
        /// The reason it was sent.
        reason: String,
    },
    /// A joined player sent a message on a game channel.
    Message {
        /// The sender.
        player: PlayerId,
        /// The channel.
        channel: ChannelId,
        /// The bytes.
        bytes: Bytes,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PeerState {
    AwaitingHello { since: Tick },
    Joined(PlayerId),
    Closing { until: Tick },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotState {
    Free,
    Connected { peer: PeerId },
    Held { until: Tick },
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    state: SlotState,
    generation: u32,
    token_expiry: Tick,
}

/// A server session over a transport: join, tokens, reconnect, leave and the player cap.
#[derive(Debug)]
pub struct SessionServer<T: Transport> {
    transport: T,
    config: ServerConfig,
    secret: ServerSecret,
    control_max: usize,
    now: Tick,
    peers: BTreeMap<PeerId, PeerState>,
    slots: Vec<Slot>,
    events: Vec<ServerEvent>,
}

impl<T: Transport> SessionServer<T> {
    /// A server session; errors when the control channel is missing, unreliable or too small.
    pub fn new(transport: T, config: ServerConfig, secret: ServerSecret) -> Result<Self, NetError> {
        config.validate()?;
        check_control_channel(&transport, config.control)?;
        let control_max = control_max_len(&transport, config.control)?;
        let free = Slot {
            state: SlotState::Free,
            generation: 0,
            token_expiry: Tick(0),
        };
        let slots = vec![free; usize::from(config.max_players.get())];
        Ok(Self {
            transport,
            config,
            secret,
            control_max,
            now: Tick(0),
            peers: BTreeMap::new(),
            slots,
            events: Vec::new(),
        })
    }

    /// Processes transport events and timers up to `now`; errors if `now` went backwards.
    pub fn poll(&mut self, now: Tick) -> Result<Vec<ServerEvent>, NetError> {
        if now < self.now {
            return Err(NetError::Invalid(format!(
                "the session clock went backwards ({} -> {})",
                self.now.0, now.0
            )));
        }
        self.now = now;
        for event in self.transport.poll() {
            self.on_transport_event(event);
        }
        self.expire_held_slots();
        self.expire_peers();
        self.refresh_tokens();
        Ok(std::mem::take(&mut self.events))
    }

    /// Sends a full snapshot to a just-joined or reconnected player, chunked to fit.
    pub fn send_snapshot(&mut self, player: PlayerId, payload: Bytes) -> Result<(), NetError> {
        let peer = self.connected_peer(player)?;
        for chunk in snapshot::split(&payload, self.control_max)? {
            self.transport
                .send(peer, self.config.control, chunk.encode())?;
        }
        Ok(())
    }

    /// Sends game bytes to a connected player; the control channel is reserved.
    pub fn send(
        &mut self,
        player: PlayerId,
        channel: ChannelId,
        bytes: Bytes,
    ) -> Result<(), NetError> {
        self.check_game_channel(channel)?;
        let peer = self.connected_peer(player)?;
        self.transport.send(peer, channel, bytes)
    }

    /// Removes a player at once (connected or held), freeing its slot; emits no event.
    pub fn kick(&mut self, player: PlayerId, reason: &str) -> Result<(), NetError> {
        let slot = self.slot(player)?;
        match slot.state {
            SlotState::Free => Err(NetError::Invalid(format!(
                "player {} isn't in the session",
                player.0
            ))),
            SlotState::Connected { peer } => {
                self.peers.remove(&peer);
                self.free_slot(player);
                self.transport.disconnect(peer, reason)
            }
            SlotState::Held { .. } => {
                self.free_slot(player);
                Ok(())
            }
        }
    }

    /// The transport peer of a connected player.
    #[must_use]
    pub fn peer_of(&self, player: PlayerId) -> Option<PeerId> {
        match self.slots.get(usize::from(player.0))?.state {
            SlotState::Connected { peer } => Some(peer),
            _ => None,
        }
    }

    /// Whether `player`'s slot is held for a reconnect.
    #[must_use]
    pub fn is_held(&self, player: PlayerId) -> bool {
        self.slots
            .get(usize::from(player.0))
            .is_some_and(|s| matches!(s.state, SlotState::Held { .. }))
    }

    /// Slots in use, connected or held.
    #[must_use]
    pub fn occupied(&self) -> usize {
        self.slots
            .iter()
            .filter(|s| s.state != SlotState::Free)
            .count()
    }

    /// The tick of the last poll.
    #[must_use]
    pub fn now(&self) -> Tick {
        self.now
    }

    /// The settings.
    #[must_use]
    pub fn config(&self) -> &ServerConfig {
        &self.config
    }

    /// The underlying transport, read-only.
    #[must_use]
    pub fn transport(&self) -> &T {
        &self.transport
    }

    fn on_transport_event(&mut self, event: TransportEvent) {
        match event {
            TransportEvent::Connected { peer } => {
                self.peers
                    .insert(peer, PeerState::AwaitingHello { since: self.now });
            }
            TransportEvent::Disconnected { peer, reason } => self.on_disconnected(peer, reason),
            TransportEvent::Message {
                peer,
                channel,
                bytes,
            } if channel == self.config.control => self.on_control(peer, &bytes),
            TransportEvent::Message {
                peer,
                channel,
                bytes,
            } => self.on_game_message(peer, channel, bytes),
        }
    }

    fn on_disconnected(&mut self, peer: PeerId, reason: DisconnectReason) {
        let Some(PeerState::Joined(player)) = self.peers.remove(&peer) else {
            return;
        };
        let until = self.now.after(self.config.grace);
        if let Some(slot) = self.slots.get_mut(usize::from(player.0)) {
            slot.state = SlotState::Held { until };
        }
        self.events.push(ServerEvent::Dropped { player, reason });
    }

    fn on_game_message(&mut self, peer: PeerId, channel: ChannelId, bytes: Bytes) {
        match self.peers.get(&peer) {
            Some(PeerState::Joined(player)) => self.events.push(ServerEvent::Message {
                player: *player,
                channel,
                bytes,
            }),
            _ => tracing::debug!(
                ?peer,
                ?channel,
                "dropped a game message from an unjoined peer"
            ),
        }
    }

    fn on_control(&mut self, peer: PeerId, bytes: &[u8]) {
        let Some(state) = self.peers.get(&peer).copied() else {
            return;
        };
        let message = match ControlMessage::decode(bytes) {
            Ok(message) => message,
            Err(err) => return self.violation(peer, state, &err.to_string()),
        };
        match (state, message) {
            (PeerState::AwaitingHello { .. }, ControlMessage::Hello { build, token }) => {
                self.on_hello(peer, &build, token);
            }
            (PeerState::AwaitingHello { .. }, ControlMessage::Leave) => {
                self.peers.remove(&peer);
                self.disconnect_quietly(peer, "left");
            }
            (PeerState::Joined(player), ControlMessage::Leave) => self.on_leave(peer, player),
            (PeerState::Closing { .. }, _) => {}
            (state, _) => self.violation(peer, state, "unexpected session message"),
        }
    }

    fn on_hello(&mut self, peer: PeerId, build: &BuildIdentity, token: Option<SessionToken>) {
        if let Err(mismatch) = concordia_net_wire::handshake::check(&self.config.build, build) {
            return self.refuse(peer, mismatch.to_string());
        }
        let admitted = match token {
            Some(token) => self.reclaim(peer, &token),
            None => self.join_fresh(peer),
        };
        if let Err(reason) = admitted {
            self.refuse(peer, reason);
        }
    }

    fn join_fresh(&mut self, peer: PeerId) -> Result<(), String> {
        let index = self
            .slots
            .iter()
            .position(|s| s.state == SlotState::Free)
            .ok_or_else(|| {
                let cap = self.config.max_players.get();
                format!("server full ({cap}/{cap})")
            })?;
        let player = PlayerId(u16::try_from(index).map_err(|_| "no player slot".to_string())?);
        self.admit(peer, player);
        self.events.push(ServerEvent::Joined { player, peer });
        Ok(())
    }

    fn reclaim(&mut self, peer: PeerId, token: &SessionToken) -> Result<(), String> {
        let player = self.check_token(token)?;
        if let SlotState::Connected { peer: old } = self.slot_state(player) {
            self.peers.remove(&old);
            self.disconnect_quietly(old, "replaced by a reconnect");
        }
        self.admit(peer, player);
        self.events.push(ServerEvent::Reconnected { player, peer });
        Ok(())
    }

    /// Checks a rejoin token; the error is the refusal reason.
    fn check_token(&self, token: &SessionToken) -> Result<PlayerId, String> {
        let player = token.player();
        if !self.secret.verify(token) {
            return Err("invalid session token (not issued by this server)".into());
        }
        let slot = self
            .slots
            .get(usize::from(player.0))
            .ok_or_else(|| format!("invalid session token (no player slot {})", player.0))?;
        if self.now >= token.expiry() {
            return Err(format!("session token for player {} expired", player.0));
        }
        if slot.generation != token.generation() {
            return Err(format!(
                "session token for player {} was replaced by a newer one",
                player.0
            ));
        }
        if slot.state == SlotState::Free {
            return Err(format!(
                "session token for player {} expired (the grace period ended)",
                player.0
            ));
        }
        Ok(player)
    }

    /// Gives `player`'s slot to `peer` with a fresh token and sends the welcome.
    fn admit(&mut self, peer: PeerId, player: PlayerId) {
        let token = self.rotate_token(player, SlotState::Connected { peer });
        self.peers.insert(peer, PeerState::Joined(player));
        self.send_control(
            peer,
            &ControlMessage::Welcome {
                player,
                token,
                server_tick: self.now,
            },
        );
    }

    /// Issues `player`'s next-generation token (invalidating older ones) and sets its state.
    fn rotate_token(&mut self, player: PlayerId, state: SlotState) -> SessionToken {
        let expiry = self.now.after(self.config.token_lifetime);
        let index = usize::from(player.0);
        debug_assert!(index < self.slots.len());
        let generation = self
            .slots
            .get(index)
            .map_or(1, |s| s.generation.wrapping_add(1));
        if let Some(slot) = self.slots.get_mut(index) {
            *slot = Slot {
                state,
                generation,
                token_expiry: expiry,
            };
        }
        self.secret.issue(player, generation, expiry)
    }

    fn on_leave(&mut self, peer: PeerId, player: PlayerId) {
        self.peers.remove(&peer);
        self.free_slot(player);
        self.disconnect_quietly(peer, "left");
        self.events.push(ServerEvent::Left {
            player,
            reason: LeaveReason::Left,
        });
    }

    fn violation(&mut self, peer: PeerId, state: PeerState, reason: &str) {
        match state {
            PeerState::AwaitingHello { .. } => self.refuse(peer, reason.to_string()),
            PeerState::Joined(player) => {
                self.peers.remove(&peer);
                self.free_slot(player);
                self.disconnect_quietly(peer, reason);
                self.events.push(ServerEvent::Left {
                    player,
                    reason: LeaveReason::Kicked(reason.to_string()),
                });
            }
            PeerState::Closing { .. } => {}
        }
    }

    fn refuse(&mut self, peer: PeerId, reason: String) {
        self.send_control(
            peer,
            &ControlMessage::Refused {
                reason: reason.clone(),
            },
        );
        let until = self.now.after(self.config.refuse_linger);
        self.peers.insert(peer, PeerState::Closing { until });
        self.events.push(ServerEvent::Refused { peer, reason });
    }

    fn expire_held_slots(&mut self) {
        let now = self.now;
        let expired: Vec<PlayerId> = (0..self.slots.len())
            .filter(|&i| matches!(self.slots[i].state, SlotState::Held { until } if until <= now))
            .filter_map(|i| u16::try_from(i).ok().map(PlayerId))
            .collect();
        for player in expired {
            self.free_slot(player);
            self.events.push(ServerEvent::Left {
                player,
                reason: LeaveReason::GraceExpired,
            });
        }
    }

    fn expire_peers(&mut self) {
        let hello_deadline = self.config.hello_timeout;
        let now = self.now;
        let stale: Vec<(PeerId, &'static str)> = self
            .peers
            .iter()
            .filter_map(|(&peer, &state)| match state {
                PeerState::AwaitingHello { since } if since.after(hello_deadline) <= now => {
                    Some((peer, "no session hello in time"))
                }
                PeerState::Closing { until } if until <= now => Some((peer, "refused")),
                _ => None,
            })
            .collect();
        for (peer, reason) in stale {
            self.peers.remove(&peer);
            self.disconnect_quietly(peer, reason);
        }
    }

    /// Re-issues tokens to connected players once half their lifetime has passed.
    fn refresh_tokens(&mut self) {
        let half = self.config.token_lifetime.get() / 2;
        let now = self.now;
        let due: Vec<(PlayerId, PeerId)> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match s.state {
                SlotState::Connected { peer } if s.token_expiry.0.saturating_sub(now.0) <= half => {
                    u16::try_from(i).ok().map(|i| (PlayerId(i), peer))
                }
                _ => None,
            })
            .collect();
        for (player, peer) in due {
            let token = self.rotate_token(player, SlotState::Connected { peer });
            self.send_control(peer, &ControlMessage::TokenRefresh { token });
        }
    }

    fn free_slot(&mut self, player: PlayerId) {
        if let Some(slot) = self.slots.get_mut(usize::from(player.0)) {
            slot.state = SlotState::Free;
        }
    }

    fn slot(&self, player: PlayerId) -> Result<&Slot, NetError> {
        self.slots.get(usize::from(player.0)).ok_or_else(|| {
            NetError::Invalid(format!(
                "player {} is outside the cap of {}",
                player.0,
                self.config.max_players.get()
            ))
        })
    }

    fn slot_state(&self, player: PlayerId) -> SlotState {
        self.slots
            .get(usize::from(player.0))
            .map_or(SlotState::Free, |s| s.state)
    }

    fn connected_peer(&self, player: PlayerId) -> Result<PeerId, NetError> {
        match self.slot(player)?.state {
            SlotState::Connected { peer } => Ok(peer),
            _ => Err(NetError::Invalid(format!(
                "player {} isn't connected",
                player.0
            ))),
        }
    }

    fn check_game_channel(&self, channel: ChannelId) -> Result<(), NetError> {
        if channel == self.config.control {
            return Err(NetError::Invalid(format!(
                "channel {channel:?} is reserved for session control"
            )));
        }
        Ok(())
    }

    /// Sends a control message; a failure means the peer is going away, which polls report.
    fn send_control(&mut self, peer: PeerId, message: &ControlMessage) {
        if let Err(err) = self
            .transport
            .send(peer, self.config.control, message.encode())
        {
            tracing::debug!(?peer, %err, "a session control message wasn't sent");
        }
    }

    fn disconnect_quietly(&mut self, peer: PeerId, reason: &str) {
        if let Err(err) = self.transport.disconnect(peer, reason) {
            tracing::debug!(?peer, %err, "a session disconnect failed");
        }
    }
}
