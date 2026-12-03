//! `rig.evaluate` (12.9): one rigged entity's pose, controls and solver stats, as numbers.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_anim::{AnimGraphPlayer, AnimPlayer, BoneReport, Pose, bone_reports};
use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, EntityRef, Method, WorldSel};
use concordia_assets::{AssetRef, Skinned};
use concordia_core::id::EntityId;
use concordia_core::math::Mat4;
use concordia_core::suggest::did_you_mean;
use concordia_reflect::Reflect;
use concordia_scene::builtin::{Transform, world_transform};
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use super::{invalid, rig_state};
use crate::engine::instance::RigInstance;
use crate::engine::library::{BoundRig, Evaluated, RigLibrary};
use crate::engine::play::PlayRigs;
use crate::format::Value;
use crate::patch::EventName;
use crate::program::{RigFrame, RigStats};

/// Evaluate a rigged entity's rig now, without changing anything: every bone's local, model and
/// world transform after the event, each control's value and the solvers' stats (iterations,
/// reach error, clamping). `controls` overrides control values for this evaluation only. In the
/// edit world the rig solves from the rest pose, as the viewport shows it; in the play world it
/// solves from the same input pose the running rig used this tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigEvaluate;

/// `rig.evaluate` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RigEvaluateParams {
    /// The rigged entity (it has `RigInstance` and `Skinned`).
    pub entity: EntityRef,
    /// "edit" (default) or "play".
    #[serde(default)]
    pub world: Option<WorldSel>,
    /// Control values to use instead of the instance's, by name (in each control's space).
    #[serde(default)]
    pub controls: BTreeMap<String, Value>,
    /// The event to run (default Forward).
    #[serde(default)]
    pub event: Option<EventName>,
}

/// `rig.evaluate` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigEvaluateResult {
    /// The rig evaluated.
    pub rig: AssetRef,
    /// The skin it is bound to.
    pub skin: AssetRef,
    /// The event run.
    pub event: EventName,
    /// Every bone after the event (blended by the instance's weight), in skin joint order.
    pub bones: Vec<BoneReport>,
    /// Every control's value after the event, by name, in its own space.
    pub controls: BTreeMap<String, Value>,
    /// What the evaluation did.
    pub stats: StatsSummary,
    /// How the input pose was chosen when it isn't the runtime's own, if so.
    pub note: Option<String>,
}

/// What one evaluation did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct StatsSummary {
    /// Units run (each pure unit once).
    pub units_run: u32,
    /// IK iterations, summed over solvers.
    pub ik_iterations: u32,
    /// Writes refused because a value wasn't finite or its space couldn't be inverted.
    pub rejected_writes: u32,
    /// Each solver unit's result, in the order they ran.
    pub solvers: Vec<SolverSummary>,
}

/// One solver unit's result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SolverSummary {
    /// The unit's name.
    pub unit: String,
    /// Iterations it ran (0 for closed-form units).
    pub iterations: u32,
    /// What it left unreached: metres for IK, radians for aim and look-at.
    pub reach_error: f32,
    /// Whether it reached its tolerance.
    pub converged: bool,
    /// Whether a fallback ran or it refused its inputs.
    pub degenerate: bool,
    /// Whether a limit clamped the result.
    pub clamped: bool,
}

impl Method for RigEvaluate {
    const NAME: &'static str = "rig.evaluate";
    const MUTATES: bool = false;
    type Params = RigEvaluateParams;
    type Result = RigEvaluateResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: RigEvaluateParams,
    ) -> Result<RigEvaluateResult, ApiError> {
        let which = p.world.unwrap_or_default();
        let library = library(engine, which)?;
        let world = engine.world(which)?;
        let id = p.entity.resolve(world)?;
        let (instance, skinned) = rigged(world, id)?;
        let bound = library.get(&instance.rig, &skinned.skin).ok_or_else(|| {
            invalid(format!(
                "rig {} isn't bound to skin {} (see rig.validate and log.tail)",
                instance.rig, skinned.skin
            ))
        })?;
        let instance = with_overrides(bound, instance, &p.controls)?;
        let (input, note) = input_pose(world, id, which, &instance, bound);
        let at = world.get::<Transform>(id).copied().unwrap_or_default();
        let event = p.event.unwrap_or_default();
        let evaluated = bound
            .evaluate(event.event(), &input, &at, &instance, library.world())
            .map_err(|e| invalid(e.to_string()))?;
        let placed = world_transform(world, id).unwrap_or(Mat4::IDENTITY);
        Ok(RigEvaluateResult {
            rig: instance.rig.clone(),
            skin: skinned.skin.clone(),
            event,
            bones: bone_reports(bound.skeleton(), &evaluated.pose, placed)?,
            controls: control_values(bound, &evaluated),
            stats: stats(bound, evaluated.frame.stats()),
            note,
        })
    }
}

/// The compiled rigs of `which` world.
fn library(engine: &Engine, which: WorldSel) -> Result<Arc<RigLibrary>, ApiError> {
    match which {
        WorldSel::edit => Ok(rig_state(engine)?.edit().library()),
        WorldSel::play => {
            engine.world(WorldSel::play)?;
            engine
                .play_state::<Arc<PlayRigs>>()
                .map(|rigs| rigs.current())
                .ok_or_else(|| {
                    ApiError::new(ApiErrorKind::Internal, "the play world has no rigs loaded")
                })
        }
    }
}

/// The entity's `RigInstance` and `Skinned`.
fn rigged(world: &World, id: EntityId) -> Result<(&RigInstance, &Skinned), ApiError> {
    let instance = world.get::<RigInstance>(id).ok_or_else(|| {
        invalid(format!("entity {id} has no RigInstance")).suggest([
            "add one with component.add {\"component\": \"RigInstance\", ...}".to_owned(),
        ])
    })?;
    let skinned = world.get::<Skinned>(id).ok_or_else(|| {
        invalid(format!(
            "entity {id} has no Skinned component; a rig runs on a skinned character"
        ))
    })?;
    Ok((instance, skinned))
}

/// `instance` with `overrides` in place of its control values; unknown names and values of the
/// wrong kind are errors.
fn with_overrides(
    bound: &BoundRig,
    instance: &RigInstance,
    overrides: &BTreeMap<String, Value>,
) -> Result<RigInstance, ApiError> {
    let mut frame: RigFrame = bound.program().frame();
    for (name, value) in overrides {
        let at = format!("/controls/{name}");
        let slot = bound.program().control(name).ok_or_else(|| {
            let near = did_you_mean(name, bound.controls().iter().map(String::as_str));
            invalid(format!("the rig has no control `{name}`"))
                .at(at.clone())
                .suggest(near.first().map(|n| format!("did you mean `{n}`?")))
        })?;
        frame
            .set_control(slot, *value)
            .map_err(|e| invalid(e.to_string()).at(at))?;
    }
    let mut instance = instance.clone();
    instance.controls.extend(overrides.clone());
    Ok(instance)
}

/// The pose the runtime solves from: the rest pose in the edit world and for unanimated
/// Simulation rigs, else the entity's `Pose` (for an animated Simulation rig, that is the pose
/// after this tick's solve, which the note says).
fn input_pose(
    world: &World,
    id: EntityId,
    which: WorldSel,
    instance: &RigInstance,
    bound: &BoundRig,
) -> (Pose, Option<String>) {
    let rest = || bound.skeleton().rest_pose();
    if which == WorldSel::edit {
        return (rest(), None);
    }
    let animated =
        world.get::<AnimPlayer>(id).is_some() || world.get::<AnimGraphPlayer>(id).is_some();
    match (instance.is_simulation(), animated, world.get::<Pose>(id)) {
        (true, false, _) | (_, _, None) => (rest(), None),
        (false, _, Some(pose)) => (pose.clone(), None),
        (true, true, Some(pose)) => (
            pose.clone(),
            Some(
                "a Simulation rig on an animated character: evaluated over its Pose after this \
                 tick's solve (the animation's own pose isn't kept)"
                    .to_owned(),
            ),
        ),
    }
}

/// Each control's value in the evaluated frame, by name.
fn control_values(bound: &BoundRig, evaluated: &Evaluated) -> BTreeMap<String, Value> {
    bound
        .controls()
        .iter()
        .filter_map(|name| {
            let slot = bound.program().control(name)?;
            Some((name.clone(), evaluated.frame.control(slot)?))
        })
        .collect()
}

/// `stats` with unit names.
fn stats(bound: &BoundRig, stats: &RigStats) -> StatsSummary {
    StatsSummary {
        units_run: stats.units_run,
        ik_iterations: stats.ik_iterations,
        rejected_writes: stats.rejected_writes,
        solvers: stats
            .solvers
            .iter()
            .map(|s| SolverSummary {
                unit: bound
                    .program()
                    .unit_name(s.unit)
                    .unwrap_or_default()
                    .to_owned(),
                iterations: s.iterations,
                reach_error: s.reach_error,
                converged: s.converged,
                degenerate: s.degenerate,
                clamped: s.clamped,
            })
            .collect(),
    }
}
