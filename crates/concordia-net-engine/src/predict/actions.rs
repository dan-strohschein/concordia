//! Predicted actions (`StartAction`, `PredictedActions`): which ones this client started and the
//! server hasn't settled. Once it processed an action's tick, its list says whether it started it.

use std::sync::Arc;

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_replication::NetId;
use concordia_terra::World;

use super::client::Side;
use super::history::Record;
use crate::rpc::RaisedRpc;
use crate::{PredictedActions, StartAction};

/// An action this client started ahead of the server.
pub(super) struct Started {
    pub(super) tick: u64,
    pub(super) entity: EntityId,
    pub(super) request: StartAction,
    /// The state before its tick.
    pub(super) before: Option<Arc<Record>>,
}

/// The actions the server hasn't settled, oldest first.
#[derive(Default)]
pub(super) struct Unsettled(Vec<Started>);

impl Unsettled {
    /// Notes which of the requests `asked` on `tick` started.
    pub(super) fn note(
        &mut self,
        world: &World,
        tick: u64,
        asked: Vec<(EntityId, StartAction)>,
        before: Option<Arc<Record>>,
    ) {
        let started = asked
            .into_iter()
            .filter(|(entity, request)| has_started(world, *entity, request.key));
        self.0.extend(started.map(|(entity, request)| Started {
            tick,
            entity,
            request,
            before: before.clone(),
        }));
    }

    /// `tick` ran again: `before` is the state before it now.
    pub(super) fn rebase(&mut self, tick: u64, before: Option<&Arc<Record>>) {
        for started in self.0.iter_mut().filter(|s| s.tick == tick) {
            started.before = before.cloned();
        }
    }

    /// The server processed the ticks up to `processed`: takes the actions it has decided on and
    /// returns those it didn't start.
    pub(super) fn settle(&mut self, processed: u64, side: &Side<'_>) -> Vec<Started> {
        let decided: Vec<Started> = self.0.extract_if(.., |s| s.tick <= processed).collect();
        let refused = |s: &Started| {
            let net = side.map.net(s.entity);
            !net.and_then(|net| servers_actions(side, net))
                .is_some_and(|actions| actions.has_started(s.request.key))
        };
        decided.into_iter().filter(refused).collect()
    }

    /// Forgets those of entities `keep` doesn't accept.
    pub(super) fn retain(&mut self, keep: impl Fn(EntityId) -> bool) {
        self.0.retain(|s| keep(s.entity));
    }
}

/// The actions `raised` asks for that haven't started yet.
pub(super) fn asked(world: &World, raised: &[RaisedRpc]) -> Vec<(EntityId, StartAction)> {
    let info = StartAction::type_info();
    raised
        .iter()
        .filter(|rpc| rpc.rpc == info.name)
        .filter_map(|rpc| {
            let request = concordia_reflect::wire::decode::<StartAction>(&rpc.args, info).ok()?;
            Some((rpc.target, request))
        })
        .filter(|(entity, request)| !has_started(world, *entity, request.key))
        .collect()
}

fn has_started(world: &World, entity: EntityId, key: u32) -> bool {
    world
        .get::<PredictedActions>(entity)
        .is_some_and(|a| a.has_started(key))
}

/// The server's list of `net`'s actions.
fn servers_actions(side: &Side<'_>, net: NetId) -> Option<PredictedActions> {
    let entity = side.replica.entity(net)?;
    let entry = side.table.component(PredictedActions::type_info().name)?;
    let field = |name: &str| {
        let properties = &side.table.properties()[entry.first..entry.end];
        let property = properties.iter().find(|p| p.field == name)?;
        let bytes = entity.property(property.id)?;
        Some(u32::from_le_bytes(bytes.as_ref().try_into().ok()?))
    };
    Some(PredictedActions {
        newest: field("newest")?,
        earlier: field("earlier")?,
    })
}
