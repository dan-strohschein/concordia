//! Which way actors face (M23a 23a.4): `ai.face` turns those with an `ai.Moves` toward where they
//! walk, and anyone whose move watches something toward that.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3, portable};
use concordia_nav::{NavAgentState, NavStatus};
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::{Phase, Schedule, SystemCtx, View, processor};
use serde::{Deserialize, Serialize};

use crate::agent::{PREPARE, thinking};
use crate::engine::THINK;
use crate::{Agent, Brain, Moving};

/// The `ai.face` processor's name.
pub const FACE: &str = "ai.face";

/// How an actor moves. Without one it moves at its `NavAgent`'s speed, and only the game turns it
/// as it walks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Moves", category = "AI", default)]
#[serde(default)]
pub struct Moves {
    /// Metres a second when walking (0: its `NavAgent`'s own speed).
    pub walk: f32,
    /// Metres a second when running (0: its `NavAgent`'s own speed).
    pub run: f32,
    /// Degrees it turns in a second.
    pub turn: f32,
    /// Whether it faces where it walks (off: the game turns it).
    pub face_travel: bool,
    /// Whether it notices an `ai.Danger` it stands in.
    pub can_dodge: bool,
    /// The shortest and longest time it takes to notice one, in seconds.
    pub reaction: (f32, f32),
}

impl Default for Moves {
    fn default() -> Self {
        Self {
            walk: 0.0,
            run: 0.0,
            turn: 360.0,
            face_travel: true,
            can_dodge: true,
            reaction: (0.2, 0.3),
        }
    }
}

/// Adds `ai.face` to `PostPhysics`, after `ai.prepare` and before `ai.think`.
pub(crate) fn add_facing(schedule: &mut Schedule) {
    schedule.add_processor(
        processor(FACE, Phase::PostPhysics)
            .reads::<Moves>()
            .reads::<Moving>()
            .reads::<NavAgentState>()
            .reads::<Agent>()
            .reads::<Brain>()
            .writes::<Transform>()
            .after(PREPARE)
            .before(THINK)
            .server_only()
            .run(face),
    );
}

/// What decides an actor's facing.
#[derive(Default)]
struct Facing {
    moves: Option<Moves>,
    /// Where a move looks, or that a task does the turning itself.
    look: Option<Vec3>,
    held: bool,
    /// The corner it walks to.
    corner: Option<Vec3>,
}

fn face(view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    let mut all: BTreeMap<EntityId, Facing> = BTreeMap::new();
    if let Ok(q) = view.query::<&Moves>() {
        q.for_each(|id, m| all.entry(id).or_default().moves = Some(*m));
    }
    if let Ok(q) = view.query::<&Moving>() {
        q.for_each(|id, m| {
            if !m.steps.is_empty() {
                let f = all.entry(id).or_default();
                f.look = m.steps.iter().find_map(|s| s.look).map(Vec3::from_array);
                f.held = m.steps.iter().any(|s| s.turns_itself);
            }
        });
    }
    if all.is_empty() {
        return;
    }
    let able = thinking(view);
    all.retain(|id, _| able.contains(id));
    let ids: Vec<EntityId> = all.keys().copied().collect();
    if let Ok(q) = view.query::<&NavAgentState>() {
        q.for_each_of(&ids, |id, state| {
            if let Some(f) = all.get_mut(&id)
                && state.status == NavStatus::Moving
            {
                f.corner = state.waypoints.get(state.next as usize).copied();
            }
        });
    }
    if let Ok(q) = view.query::<&mut Transform>() {
        q.for_each_of(&ids, |id, t| {
            let Some(f) = all.get(&id) else { return };
            let moves = f.moves.unwrap_or_default();
            let travel = f.corner.filter(|_| f.moves.is_some() && moves.face_travel);
            let toward = match f.held {
                true => None,
                false => f.look.or(travel),
            };
            let step = moves.turn.to_radians() * ctx.dt;
            if let Some((yaw, _)) = toward.and_then(|p| turned(t, p, step))
                && wrap_angle(yaw - yaw_of(t)).abs() > 1e-5
            {
                t.rotation = Quat::from_rotation_y(yaw);
            }
        });
    }
}

/// The angle `t` faces around Y (0: +Z, turning toward +X).
pub(crate) fn yaw_of(t: &Transform) -> f32 {
    let forward = t.rotation * Vec3::Z;
    portable::atan2f(forward.x, forward.z)
}

/// The angle after turning toward `point` by at most `step` radians, and whether that is all the
/// way (none: it stands on the point).
pub(crate) fn turned(t: &Transform, point: Vec3, step: f32) -> Option<(f32, bool)> {
    let d = point - t.translation;
    if d.x.abs() + d.z.abs() <= 1e-6 {
        return None;
    }
    let goal = portable::atan2f(d.x, d.z);
    let now = yaw_of(t);
    let left = wrap_angle(goal - now);
    match left.abs() <= step + 1e-4 {
        true => Some((goal, true)),
        false => Some((now + step.copysign(left), false)),
    }
}

/// `angle` in radians brought into −π to π.
fn wrap_angle(angle: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    match angle {
        a if a > PI => a - TAU,
        a if a < -PI => a + TAU,
        a => a,
    }
}
