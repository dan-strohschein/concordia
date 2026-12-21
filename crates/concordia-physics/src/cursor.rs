//! `physics.cursor_over` (M21 21.91, ADR-0526; same tick since 21.92, ADR-0527): an input system
//! in `PrePhysics` where every view with [`CursorOverEvents`] traces its pointer ray against the
//! last step's poses and raises [`CursorOver`]/[`CursorOut`] for this tick when the nearest object
//! under it changes (Unreal's mouse-over events at the start of the frame, Godot's physics
//! picking).

use concordia_core::id::EntityId;
use concordia_script_protocol::cursor::{CursorOut, CursorOver, CursorOverEvents};
use concordia_script_protocol::input::ScreenView;
use concordia_terra::{SystemCtx, World, system};

use crate::layers::LayerMask;
use crate::module::PhysicsQueries;
use crate::query::{QueryFilter, Trace};
use crate::runtime::RayHit;

/// The system's name.
pub const CURSOR_OVER: &str = "physics.cursor_over";

/// The cursor-over input system: after `input.actions` publishes the view, before the phase's
/// processors.
pub(crate) fn cursor_system() -> impl concordia_terra::System {
    system(CURSOR_OVER, |world: &mut World, _: &SystemCtx<'_>| {
        let Some(queries) = world.resource::<PhysicsQueries>().cloned() else {
            return;
        };
        cursor_over(world, |trace| queries.trace(trace).ok());
    })
    .after_if_present("input.actions")
    .input()
}

/// Updates every view with [`CursorOverEvents`] in id order through `trace` (a physics trace's
/// hits, nearest first), raising each change for this tick: the out before the over.
pub fn cursor_over(world: &mut World, trace: impl Fn(&Trace) -> Option<Vec<RayHit>>) {
    let views: Vec<EntityId> = world
        .entity_ids_sorted()
        .into_iter()
        .filter(|id| world.get::<CursorOverEvents>(*id).is_some())
        .collect();
    for view in views {
        let Some(events) = world.get::<CursorOverEvents>(view).cloned() else {
            continue;
        };
        let under = world
            .get::<ScreenView>(view)
            .and_then(|screen| cursor_trace(screen, &events))
            .and_then(|t| trace(&t))
            .and_then(|hits| hits.first().map(|h| h.entity));
        let Some((left, entered)) = world
            .get_mut::<CursorOverEvents>(view)
            .and_then(|e| e.update(under))
        else {
            continue;
        };
        if let Some(left) = left {
            world.signal_now(left, CursorOut { view });
        }
        if let Some(entered) = entered {
            world.signal_now(entered, CursorOver { view });
        }
    }
}

/// The line trace down the view's pointer ray that `events` asks for.
fn cursor_trace(screen: &ScreenView, events: &CursorOverEvents) -> Option<Trace> {
    let ray = screen.pointer_ray()?;
    let length = events.trace_length()?;
    Some(Trace {
        filter: QueryFilter {
            layers: LayerMask(events.layers),
            sensors: events.sensors,
            ..QueryFilter::default()
        },
        ..Trace::line(ray.origin(), ray.origin() + ray.dir() * length)
    })
}
