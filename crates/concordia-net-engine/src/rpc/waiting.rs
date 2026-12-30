//! Server RPCs a client raises before it has joined: they wait here, in order, until the join
//! snapshot gives their targets network ids.

use super::RaisedRpc;
use crate::NetEngineError;

/// The most RPCs that wait for a join.
pub const MAX_WAITING_RPCS: usize = 256;

/// RPCs waiting for the join, oldest first, at most [`MAX_WAITING_RPCS`].
#[derive(Debug, Clone, Default)]
pub struct WaitingRpcs(Vec<RaisedRpc>);

impl WaitingRpcs {
    /// Keeps `rpc` until the join; refuses it, by name, when the queue is full.
    pub fn push(&mut self, rpc: RaisedRpc) -> Result<(), NetEngineError> {
        if self.0.len() >= MAX_WAITING_RPCS {
            return Err(NetEngineError::Rpc(format!(
                "{} on {} was not sent: {MAX_WAITING_RPCS} rpcs already wait for the join",
                rpc.rpc, rpc.target
            )));
        }
        self.0.push(rpc);
        Ok(())
    }

    /// Takes every waiting RPC, oldest first.
    pub fn take(&mut self) -> Vec<RaisedRpc> {
        std::mem::take(&mut self.0)
    }

    /// How many wait.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// True when none wait.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
