//! Danger (M23a 23a.4): the game marks an area with `ai.Danger` for as long as it is dangerous.
//! Actors standing in it notice after a short reaction time. The engine never knows the cause.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_core::rng::SimRng;
use concordia_nav::NavAgent;
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::{Phase, Schedule, SystemCtx, View, processor};
use serde::{Deserialize, Serialize};

use crate::agent::{PREPARE, seeded_delay, thinking};
use crate::engine::THINK;
use crate::query::on_circle;
use crate::{Agent, BbType, BbValue, Blackboard, Brain, Moves};

/// The `ai.dangers` processor's name.
pub const DANGERS: &str = "ai.dangers";

/// The `Bool` blackboard key that is true while an actor stands in a danger it has noticed.
pub const IN_DANGER: &str = "in_danger";

/// How far above or below an area still counts as in it, in metres.
const REACH: f32 = 2.0;

/// The width taken for an actor without a `NavAgent`.
const WIDTH: f32 = 0.4;

/// A dangerous area's outline, in its entity's space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.DangerShape")]
pub enum DangerShape {
    /// A disc.
    Circle {
        /// Metres.
        radius: f32,
    },
    /// A rectangle.
    Rect {
        /// Metres from the middle to each side along X.
        half_x: f32,
        /// Metres from the middle to each side along Z.
        half_z: f32,
    },
}

impl Default for DangerShape {
    fn default() -> Self {
        Self::Circle { radius: 1.0 }
    }
}

/// An area actors should leave, around its entity's `Transform`. Remove it when the danger is past.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Danger", category = "AI", default)]
#[serde(default)]
pub struct Danger {
    /// Its outline.
    pub shape: DangerShape,
}

impl Danger {
    /// Whether `p` is in the area or closer than `margin` to it.
    pub(crate) fn holds(&self, t: &Transform, p: Vec3, margin: f32) -> bool {
        let l = local(t, p);
        l.y.abs() <= REACH
            && match self.shape {
                DangerShape::Circle { radius } => {
                    Vec3::new(l.x, 0.0, l.z).length() < radius + margin
                }
                DangerShape::Rect { half_x, half_z } => {
                    l.x.abs() < half_x + margin && l.z.abs() < half_z + margin
                }
            }
    }

    /// Points `margin` outside the area, nearest to `p` first.
    pub(crate) fn exits(&self, t: &Transform, p: Vec3, margin: f32) -> Vec<Vec3> {
        let l = local(t, p);
        let mut exits: Vec<Vec3> = match self.shape {
            DangerShape::Circle { radius } => {
                let middle = Vec3::new(0.0, l.y, 0.0);
                let straight = concordia_core::math::portable::atan2f(l.x, l.z);
                [
                    0.0f32, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0, 135.0, -135.0, 180.0,
                ]
                .iter()
                .map(|a| on_circle(middle, radius + margin, straight + a.to_radians()))
                .collect()
            }
            DangerShape::Rect { half_x, half_z } => {
                let (x, z) = (half_x + margin, half_z + margin);
                vec![
                    Vec3::new(x, l.y, l.z),
                    Vec3::new(-x, l.y, l.z),
                    Vec3::new(l.x, l.y, z),
                    Vec3::new(l.x, l.y, -z),
                ]
            }
        };
        exits.sort_by(|a, b| a.distance(l).total_cmp(&b.distance(l)));
        exits
            .into_iter()
            .map(|e| t.translation + t.rotation * e)
            .collect()
    }
}

fn local(t: &Transform, p: Vec3) -> Vec3 {
    t.rotation.inverse() * (p - t.translation)
}

/// How much room an actor needs beside an area.
pub(crate) fn width(nav: Option<&NavAgent>) -> f32 {
    nav.map_or(WIDTH, |n| n.radius)
}

/// An area an actor stands in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Alarm")]
pub struct Alarm {
    /// The entity with the `ai.Danger`.
    pub area: EntityId,
    /// The tick the actor notices it.
    pub due: u64,
}

/// The dangers an actor stands in (added with the first).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Alarms", category = "AI", default)]
pub struct Alarms {
    /// The areas.
    pub areas: Vec<Alarm>,
}

impl Alarms {
    /// The areas it has noticed by `tick`.
    pub(crate) fn noticed(&self, tick: u64) -> impl Iterator<Item = EntityId> + '_ {
        self.areas
            .iter()
            .filter(move |a| a.due <= tick)
            .map(|a| a.area)
    }
}

/// Every dangerous area and where it is.
pub(crate) fn dangers(view: &mut View<'_>) -> BTreeMap<EntityId, (Danger, Transform)> {
    let mut all = BTreeMap::new();
    if let Ok(q) = view.query::<(&Danger, &Transform)>() {
        q.for_each(|id, (d, t)| {
            all.insert(id, (*d, *t));
        });
    }
    all
}

/// Adds `ai.dangers` to `PostPhysics`, after `ai.prepare` and before `ai.think`.
pub(crate) fn add_dangers(schedule: &mut Schedule) {
    schedule.add_processor(
        processor(DANGERS, Phase::PostPhysics)
            .reads::<Danger>()
            .reads::<Transform>()
            .reads::<NavAgent>()
            .reads::<Moves>()
            .reads::<Alarms>()
            .reads::<Agent>()
            .reads::<Brain>()
            .writes::<Blackboard>()
            .reads_resource::<SimRng>()
            .after(PREPARE)
            .before(THINK)
            .server_only()
            .run(notice),
    );
}

fn notice(view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    let areas = dangers(view);
    let mut before: BTreeMap<EntityId, Alarms> = BTreeMap::new();
    if let Ok(q) = view.query::<&Alarms>() {
        q.for_each(|id, a| {
            if !a.areas.is_empty() {
                before.insert(id, a.clone());
            }
        });
    }
    if areas.is_empty() && before.is_empty() {
        return;
    }
    let mut now = standing_in(view, &areas);
    for (id, (alarms, reaction)) in &mut now {
        let known = before.get(id);
        for alarm in &mut alarms.areas {
            let old = known.and_then(|k| k.areas.iter().find(|a| a.area == alarm.area));
            alarm.due = match old {
                Some(old) => old.due,
                None => ctx.tick.0 + seeded_delay(view, ctx, DANGERS, *id, *reaction),
            };
        }
    }
    let mut ids: Vec<EntityId> = before.keys().chain(now.keys()).copied().collect();
    ids.sort();
    ids.dedup();
    if let Ok(q) = view.query::<&mut Blackboard>() {
        q.for_each_of(&ids, |id, bb| {
            if bb.keys.get(IN_DANGER) == Some(&BbType::Bool) {
                let alarmed = now
                    .get(&id)
                    .is_some_and(|(a, _)| a.noticed(ctx.tick.0).next().is_some());
                let _ = bb.set(IN_DANGER, BbValue::Bool(alarmed));
            }
        });
    }
    if let Ok(commands) = view.commands() {
        for id in ids {
            let new = now.remove(&id).map(|(a, _)| a).unwrap_or_default();
            if before.get(&id) != Some(&new) {
                commands.insert(id, new);
            }
        }
    }
}

/// The actors that stand in an area and may dodge, with those areas and their reaction times.
fn standing_in(
    view: &mut View<'_>,
    areas: &BTreeMap<EntityId, (Danger, Transform)>,
) -> BTreeMap<EntityId, (Alarms, (f32, f32))> {
    let ids: Vec<EntityId> = thinking(view).into_iter().collect();
    let mut moves = BTreeMap::new();
    if let Ok(q) = view.query::<&Moves>() {
        q.for_each_of(&ids, |id, m| {
            moves.insert(id, *m);
        });
    }
    let mut widths = BTreeMap::new();
    if let Ok(q) = view.query::<&NavAgent>() {
        q.for_each_of(&ids, |id, n| {
            widths.insert(id, width(Some(n)));
        });
    }
    let mut inside = BTreeMap::new();
    if let Ok(q) = view.query::<&Transform>() {
        q.for_each_of(&ids, |id, t| {
            let settings = moves.get(&id).copied().unwrap_or_default();
            let margin = widths.get(&id).copied().unwrap_or(WIDTH);
            let held = areas
                .iter()
                .filter(|(_, (d, at))| settings.can_dodge && d.holds(at, t.translation, margin));
            let areas: Vec<Alarm> = held
                .map(|(area, _)| Alarm {
                    area: *area,
                    due: 0,
                })
                .collect();
            if !areas.is_empty() {
                inside.insert(id, (Alarms { areas }, settings.reaction));
            }
        });
    }
    inside
}
