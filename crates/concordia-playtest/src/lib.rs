//! Multi-client play-testing (M22 22.3d): `net.playtest.*`. The engine that is asked becomes the
//! server, so its play world, inspector and viewport show the authority's side; each client is a
//! `concordia run --connect` process with its own window, driven over its stdin and stdout. The
//! editor and agents use the same methods. Packaged games never have them.

mod client;
mod error;
mod methods;
mod module;
mod pipe;
mod program;

pub use error::PlaytestError;
pub use methods::{
    ClientState, LinkParams, NetPlaytestCall, NetPlaytestCallParams, NetPlaytestCallResult,
    NetPlaytestLink, NetPlaytestStart, NetPlaytestStartParams, NetPlaytestStatus, NetPlaytestStop,
    NetPlaytestStopParams, PlaytestClient, PlaytestStatus,
};
pub use module::PlaytestModule;
pub use program::Program;

/// The most clients one play-test starts.
pub const MAX_CLIENTS: u16 = 4;
