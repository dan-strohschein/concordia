//! Network role tags (M22 22.2c, ADR-0460): which side of a session runs each processor and
//! exclusive system. Without a role set, a schedule runs everything, exactly as before.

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
    /// True if a system tagged with this side runs as `role`.
    pub fn runs_as(self, role: NetRunRole) -> bool {
        !matches!(
            (self, role),
            (NetSide::Server, NetRunRole::Client) | (NetSide::Client, NetRunRole::Server)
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
    /// The simulation components it declares writing (presentation writes excluded).
    pub writes: Vec<&'static str>,
}

/// The components with replicated fields (server-authoritative), inserted by the net module so
/// [`Schedule::plan`](crate::Schedule::plan) refuses a client-only processor that writes one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplicatedComponents(pub std::collections::BTreeSet<String>);
