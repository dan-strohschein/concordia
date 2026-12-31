//! 22.3a: client-side prediction with server reconciliation (ADR-0462). Off by default. The server
//! marks an entity [`NetPredicted`] and a system says `.predicted()`; the owning client then runs
//! that system at once on its own inputs, and corrects itself when the server disagrees.
//!
//! Inputs are server RPCs marked `predicted`. Each travels under the client's tick in an
//! [`InputFrame`]; the server feeds them to its simulation one client tick per server tick
//! ([`InputBuffer`]) and says with each snapshot which one the snapshot includes ([`Processed`]).
//! The client then compares what it had after that tick ([`Prediction`]).
//!
//! 22.3b adds predicted actions (`actions`) and the way out for cosmetics (`cosmetics`).

mod actions;
mod buffer;
mod client;
mod cosmetics;
mod header;
mod history;
mod input;
mod smooth;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

pub use buffer::{
    InputBuffer, InputStats, MAX_CREDIT_TICKS, MAX_LEAD_TICKS, MAX_QUEUED_TICKS, RESYNC_TICKS,
};
pub(crate) use client::Side;
pub use client::{Prediction, PredictionStats};
pub(crate) use header::processed_by_server;
pub use header::{MAX_HEADER, Processed, split_header, with_header};
pub use input::{INPUTS_VERSION, InputFrame, MAX_INPUT_TICKS, decode_inputs, encode_inputs};

/// Marks an entity its owning client may predict (its `NetOwner`), if that client's
/// `[net.prediction]` is on. The server sets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(category = "Networking", default)]
#[serde(default, deny_unknown_fields)]
pub struct NetPredicted {
    /// Whether it is predicted now (turn it off for a cutscene, say).
    #[reflect(replicated(owner_only))]
    pub on: bool,
}

impl Default for NetPredicted {
    fn default() -> Self {
        Self { on: true }
    }
}
