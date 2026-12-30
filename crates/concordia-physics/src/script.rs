//! Physics as gameplay scripts' trace service (M21 21.27): the protocol's traces and overlaps
//! answered by [`PhysicsQueries`], so scripts query the same world processors do.

use concordia_core::id::EntityId;
use concordia_script_protocol::QueryServices;
use concordia_script_protocol::query::{
    OverlapQuery, QueryFilter as ScriptFilter, QueryShape as ScriptShape, TraceHit, TraceQuery,
    TraceService,
};
use concordia_terra::World;

use crate::layers::LayerMask;
use crate::module::PhysicsQueries;
use crate::query::{QueryFilter, QueryShape, Trace};

impl TraceService for PhysicsQueries {
    fn trace(&self, q: &TraceQuery) -> Result<Vec<TraceHit>, String> {
        let trace = Trace {
            shape: shape(q.shape),
            from: q.start,
            to: q.end,
            rotation: q.rotation,
            filter: filter(&q.filter),
            multi: q.multi,
        };
        let hits = PhysicsQueries::trace(self, &trace).map_err(|e| e.to_string())?;
        Ok(hits
            .into_iter()
            .map(|h| TraceHit {
                entity: h.entity,
                position: h.point,
                normal: h.normal,
                distance: h.distance,
            })
            .collect())
    }

    fn overlap(&self, q: &OverlapQuery) -> Result<Vec<EntityId>, String> {
        PhysicsQueries::overlap(self, shape(q.shape), q.at, q.rotation, &filter(&q.filter))
            .map_err(|e| e.to_string())
    }
}

/// Makes `queries` the play world's trace service.
pub(crate) fn serve(world: &mut World, queries: PhysicsQueries) {
    let mut services = world
        .resource::<QueryServices>()
        .cloned()
        .unwrap_or_default();
    services.traces = Some(std::sync::Arc::new(queries));
    world.insert_resource(services);
}

fn shape(s: ScriptShape) -> QueryShape {
    match s {
        ScriptShape::Line => QueryShape::Line,
        ScriptShape::Sphere(radius) => QueryShape::Sphere { radius },
        ScriptShape::Capsule(half_height, radius) => QueryShape::Capsule {
            half_height,
            radius,
        },
        ScriptShape::Box(half_extents) => QueryShape::Box { half_extents },
    }
}

fn filter(f: &ScriptFilter) -> QueryFilter {
    QueryFilter {
        layers: LayerMask(f.layers),
        groups: f.groups,
        ignore: f.ignore.clone(),
        solids: f.solids,
        sensors: f.sensors,
        characters: f.characters,
        seen_by: f.seen_by,
    }
}
