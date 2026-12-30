//! Cosmetics of predicted systems: the multicast RPCs they raise (`PlayCue`, `VfxBurst`, a game's
//! own). They leave the prediction pass for the client's other systems the first time a tick is
//! predicted, never when it runs again, and the server's own multicast of one is then dropped.

use bytes::Bytes;
use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_replication::NetId;
use concordia_script_protocol::audio::{PlayCue, StopCue};
use concordia_terra::World;

use super::client::Side;
use crate::rpc::{RaisedRpc, RpcCall, address, raise_local};

/// Ticks after the server processed a cosmetic's tick in which its multicast may still come.
const LATE_TICKS: u64 = 30;
/// The most cosmetics remembered; the oldest are forgotten first.
const MOST: usize = 256;

/// One cosmetic played ahead of the server.
struct Played {
    tick: u64,
    entity: EntityId,
    rpc: &'static str,
    target: NetId,
    args: Bytes,
}

/// The cosmetics whose multicast is still to come.
#[derive(Default)]
pub(super) struct Cosmetics(Vec<Played>);

impl Cosmetics {
    /// Hands what predicted systems raised on `tick` to the client's other systems.
    pub(super) fn play(
        &mut self,
        world: &mut World,
        side: &Side<'_>,
        tick: u64,
        raised: Vec<RaisedRpc>,
    ) {
        for rpc in raised {
            if let Err(e) = raise_local(world, side.rpcs, &rpc) {
                crate::driver::warn("predicted cosmetic not played", &e);
                continue;
            }
            if let Some(call) = address(&rpc, side.map) {
                self.0.push(Played {
                    tick,
                    entity: rpc.target,
                    rpc: rpc.rpc,
                    target: call.target,
                    args: rpc.args,
                });
            }
        }
        let extra = self.0.len().saturating_sub(MOST);
        self.0.drain(..extra);
    }

    /// Whether `call` is the server's copy of one played here (which counts for one copy).
    pub(super) fn take(&mut self, call: &RpcCall) -> bool {
        let same = |p: &Played| p.rpc == call.rpc && p.target == call.target && p.args == call.args;
        match self.0.iter().position(same) {
            Some(at) => {
                self.0.remove(at);
                true
            }
            None => false,
        }
    }

    /// Forgets those whose multicast is overdue (lost, or never sent).
    pub(super) fn expire(&mut self, processed: u64) {
        self.0
            .retain(|p| p.tick.saturating_add(LATE_TICKS) >= processed);
    }

    /// The server rejected what `entity` did on `tick`: stops the cues it played then.
    pub(super) fn undo(&mut self, world: &mut World, entity: EntityId, tick: u64) {
        let info = PlayCue::type_info();
        let undone = self
            .0
            .extract_if(.., |p| p.tick == tick && p.entity == entity);
        for played in undone.filter(|p| p.rpc == info.name) {
            if let Ok(play) = concordia_reflect::wire::decode::<PlayCue>(&played.args, info) {
                world.signal(
                    entity,
                    StopCue {
                        cue: Some(play.cue),
                    },
                );
            }
        }
    }
}
