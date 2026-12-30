//! Network role tags (M22 22.2c, ADR-0460): which side of a session runs each processor and
//! exclusive system. Without a role set, a schedule runs everything, exactly as before.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Client-local: this client predicts the entity, so predicted systems may touch it. The network
/// module keeps it; never author it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Networking")]
#[serde(deny_unknown_fields)]
pub struct Predicted {}

/// Whether a system is running in a client's prediction pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PredictedRun {
    /// No: a normal tick.
    #[default]
    No,
    /// The first time this tick is predicted.
    First,
    /// This tick is predicted again, after a correction (don't repeat cosmetics).
    Again,
}

/// Where a processor or exclusive system runs in a networked session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NetSide {
    /// On the server, on clients and standalone (the default).
    #[default]
    Both,
    /// On the server and standalone, never on clients (authoritative simulation).
    Server,
    /// On clients and standalone, never on the server (local presentation and input).
    Client,
    /// On the server and standalone as usual; on a client only in the prediction pass, over the
    /// entities it predicts (M22 22.3a, ADR-0462).
    Predicted,
}

/// The role a schedule runs as; set with [`Schedule::set_net_role`](crate::Schedule::set_net_role).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NetRunRole {
    /// No network: runs every system.
    #[default]
    Standalone,
    /// The authority: skips client-only systems.
    Server,
    /// A player: skips server-only systems.
    Client,
}

impl NetSide {
    /// True if a system tagged with this side runs in a normal tick as `role`.
    pub fn runs_as(self, role: NetRunRole) -> bool {
        !matches!(
            (self, role),
            (NetSide::Server | NetSide::Predicted, NetRunRole::Client)
                | (NetSide::Client, NetRunRole::Server)
        )
    }
}

/// One scheduled node's role tag and declared component writes (exclusive systems declare none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideAccess<'a> {
    /// The processor or system name.
    pub name: &'a str,
    /// Its role tag.
    pub side: NetSide,
    /// True for an exclusive system (its access is undeclared).
    pub exclusive: bool,
    /// The simulation components it declares writing (presentation writes excluded). An exclusive
    /// system declares only what it predicts.
    pub writes: Vec<&'static str>,
}

/// The components with replicated fields (server-authoritative), inserted by the net module so
/// [`Schedule::plan`](crate::Schedule::plan) refuses a client-only processor that writes one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplicatedComponents(pub std::collections::BTreeSet<String>);
