//! `[net.simulate]` (M22 22.3e): a client's connection made worse on purpose, to play a game as it
//! feels far from its server. It wraps the client's real transport in `concordia-net`'s
//! [`LinkSimulator`], moved on by one simulation tick each tick, and can change while playing.

use std::time::Duration;

use bytes::Bytes;
use concordia_net::link::{LinkSettings, LinkSimulator, MAX_LINK_DELAY, PeerLink, Probability};
use concordia_net::{ChannelId, Delivery, NetError, PeerId, Transport, TransportEvent};
use serde::{Deserialize, Serialize};

use crate::NetEngineError;

/// The most latency or jitter a session may simulate, in milliseconds.
const MOST_MS: u32 = 2000;
/// The simulator's seed: the same traffic meets the same luck.
const SEED: u64 = 0x6c61_675f_7369_6d00;

/// `[net.simulate]` in `concordia.toml`: a client's connection made worse. Every number is for
/// **one way** and applies in both directions, so `latency_ms = 75` adds 150 ms to the round trip.
/// All zero (the default) is off.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SimulateSection {
    /// Client: milliseconds added to every message, one way (messages wait for the next tick, so
    /// up to a tick more).
    pub latency_ms: u32,
    /// Client: how much each message's latency varies, up to this many milliseconds more or less.
    pub jitter_ms: u32,
    /// Client: the share of unreliable messages lost each way, 0–1 (reliable ones are only late).
    pub loss: f64,
}

impl SimulateSection {
    /// Whether it changes nothing.
    pub fn is_off(&self) -> bool {
        *self == Self::default()
    }

    /// Checks every value; the error names the field and its allowed range.
    pub fn check(&self) -> Result<(), NetEngineError> {
        crate::config::within("simulate.latency_ms", self.latency_ms, 0, MOST_MS)?;
        crate::config::within("simulate.jitter_ms", self.jitter_ms, 0, MOST_MS)?;
        self.probability().map(drop)
    }

    fn probability(&self) -> Result<Probability, NetEngineError> {
        Probability::new(self.loss).map_err(|_| {
            NetEngineError::Config(format!("simulate.loss must be 0–1, got {}", self.loss))
        })
    }

    /// The link it asks for.
    fn link(&self) -> Result<PeerLink, NetEngineError> {
        self.check()?;
        Ok(PeerLink::symmetric(LinkSettings {
            latency: Duration::from_millis(self.latency_ms.into()),
            jitter: Duration::from_millis(self.jitter_ms.into()),
            loss: self.probability()?,
            ..LinkSettings::default()
        }))
    }
}

/// A client's transport: the real one, or the real one behind a simulated link.
pub struct ClientLink {
    path: Path,
    section: SimulateSection,
}

enum Path {
    Direct(Box<dyn Transport>),
    Simulated(Box<LinkSimulator<Box<dyn Transport>>>),
}

impl ClientLink {
    /// `transport` as it is.
    pub fn new(transport: Box<dyn Transport>) -> Self {
        Self {
            path: Path::Direct(transport),
            section: SimulateSection::default(),
        }
    }

    /// What it simulates now.
    pub fn section(&self) -> SimulateSection {
        self.section
    }

    /// Simulates `section` from now on; what is on its way keeps its time. Switched off again, the
    /// simulator stays as a perfect link. Errors, changing nothing, on a bad value.
    pub fn simulate(&mut self, section: SimulateSection) -> Result<(), NetEngineError> {
        let link = section.link()?;
        match &mut self.path {
            Path::Direct(_) if section.is_off() => {}
            Path::Direct(direct) => {
                let transport = std::mem::replace(direct, Box::new(Unplugged));
                let simulator = LinkSimulator::with_link(transport, SEED, link)?;
                self.path = Path::Simulated(Box::new(simulator));
            }
            Path::Simulated(simulator) => simulator.set_default_link(link)?,
        }
        self.section = section;
        Ok(())
    }

    /// A tick of `dt` has passed.
    pub fn advance(&mut self, dt: Duration) -> Result<(), NetEngineError> {
        match &mut self.path {
            Path::Direct(_) => Ok(()),
            Path::Simulated(simulator) => Ok(simulator.advance(dt)?),
        }
    }

    /// Delivers everything still on its way at the next poll, and stops simulating.
    pub fn hurry(&mut self) -> Result<(), NetEngineError> {
        self.simulate(SimulateSection::default())?;
        self.advance(2 * MAX_LINK_DELAY)
    }

    fn transport(&self) -> &dyn Transport {
        match &self.path {
            Path::Direct(transport) => transport,
            Path::Simulated(simulator) => simulator,
        }
    }

    fn transport_mut(&mut self) -> &mut dyn Transport {
        match &mut self.path {
            Path::Direct(transport) => transport,
            Path::Simulated(simulator) => simulator,
        }
    }
}

impl std::fmt::Debug for ClientLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientLink")
            .field("section", &self.section)
            .finish_non_exhaustive()
    }
}

impl Transport for ClientLink {
    fn send(&mut self, peer: PeerId, channel: ChannelId, bytes: Bytes) -> Result<(), NetError> {
        self.transport_mut().send(peer, channel, bytes)
    }

    fn poll(&mut self) -> Vec<TransportEvent> {
        self.transport_mut().poll()
    }

    fn disconnect(&mut self, peer: PeerId, reason: &str) -> Result<(), NetError> {
        self.transport_mut().disconnect(peer, reason)
    }

    fn delivery(&self, channel: ChannelId) -> Option<Delivery> {
        self.transport().delivery(channel)
    }

    fn max_message_len(&self, channel: ChannelId) -> Option<usize> {
        self.transport().max_message_len(channel)
    }
}

/// Stands in for the real transport while that moves into the simulator.
struct Unplugged;

impl Transport for Unplugged {
    fn send(&mut self, peer: PeerId, _: ChannelId, _: Bytes) -> Result<(), NetError> {
        Err(NetError::UnknownPeer(peer))
    }

    fn poll(&mut self) -> Vec<TransportEvent> {
        Vec::new()
    }

    fn disconnect(&mut self, peer: PeerId, _: &str) -> Result<(), NetError> {
        Err(NetError::UnknownPeer(peer))
    }

    fn delivery(&self, _: ChannelId) -> Option<Delivery> {
        None
    }

    fn max_message_len(&self, _: ChannelId) -> Option<usize> {
        None
    }
}
