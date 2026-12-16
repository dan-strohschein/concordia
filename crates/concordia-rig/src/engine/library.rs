//! `RigLibrary` (12.6b): rigs compiled per (rig, skeleton), loaded once per play world (like
//! `AnimLibrary`) or per edit-world change, and the solve every runtime path shares.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_anim::{Pose, Skeleton, blend_transform};
use concordia_assets::{AssetDb, AssetKind, AssetRef, Skinned};
use concordia_scene::builtin::Transform;
use concordia_terra::World;

use crate::engine::instance::RigInstance;
use crate::format::{Rig, Value, write_rig};
use crate::program::{RigError, RigEvent, RigFrame, RigProgram, compile};
use crate::unit::UnitCatalog;
use crate::world::RigWorld;

/// One rig bound to one skeleton, with the hash of its canonical text.
#[derive(Debug)]
pub struct BoundRig {
    program: RigProgram,
    skeleton: Arc<Skeleton>,
    hash: String,
    animatable: BTreeMap<String, Value>,
    controls: Vec<String>,
}

/// One evaluation of a bound rig: the pose blended by the instance's weight, and the frame it
/// ran in (control values and stats).
#[derive(Debug)]
pub struct Evaluated {
    /// The input pose with the solved one blended over it by the instance's weight.
    pub pose: Pose,
    /// The frame after the event ran.
    pub frame: RigFrame,
}

impl BoundRig {
    /// Compiles `rig` against `skeleton` with `units`.
    pub fn compile(
        rig: &Rig,
        skeleton: Arc<Skeleton>,
        units: &dyn UnitCatalog,
    ) -> Result<Self, RigError> {
        let program = compile(rig, &skeleton, units)?;
        let animatable = animatable(rig, &program);
        Ok(Self {
            program,
            skeleton,
            hash: rig_hash(rig),
            animatable,
            controls: rig.controls.keys().cloned().collect(),
        })
    }

    /// The controls clips may key, with the values they hold before anything sets them.
    pub fn animatable_controls(&self) -> &BTreeMap<String, Value> {
        &self.animatable
    }

    /// The rig's control names, sorted.
    pub fn controls(&self) -> &[String] {
        &self.controls
    }

    /// The compiled program.
    pub fn program(&self) -> &RigProgram {
        &self.program
    }

    /// The skeleton it is bound to.
    pub fn skeleton(&self) -> &Arc<Skeleton> {
        &self.skeleton
    }

    /// BLAKE3 hex of the rig's canonical text (its replay fingerprint).
    pub fn hash(&self) -> &str {
        &self.hash
    }

    /// `instance` solved over `input` with the character at `world`: controls and parameters set
    /// by name (unknown names and refused values keep their initial value), the forward event
    /// run, and the result blended over `input` by the instance's weight.
    /// `rig_world` answers `GroundProbe`s (none: they never hit).
    pub fn solve(
        &self,
        input: &Pose,
        world: &Transform,
        instance: &RigInstance,
        rig_world: Option<&Arc<dyn RigWorld>>,
    ) -> Result<Pose, RigError> {
        if !has_weight(instance.weight) {
            return Ok(input.clone());
        }
        self.evaluate(RigEvent::Forward, input, world, instance, rig_world)
            .map(|e| e.pose)
    }

    /// [`BoundRig::solve`] for any `event`, keeping the frame: the event always runs (a zero
    /// weight only leaves the pose at `input`).
    pub fn evaluate(
        &self,
        event: RigEvent,
        input: &Pose,
        world: &Transform,
        instance: &RigInstance,
        rig_world: Option<&Arc<dyn RigWorld>>,
    ) -> Result<Evaluated, RigError> {
        let mut frame = self.program.frame();
        frame.set_pose(input)?;
        frame.set_world(*world)?;
        frame.set_rig_world(rig_world.cloned());
        for (name, value) in &instance.controls {
            if let Some(slot) = self.program.control(name) {
                let _refused_keeps_initial = frame.set_control(slot, *value);
            }
        }
        for (name, value) in &instance.params {
            if let Some(slot) = self.program.param(name) {
                let _refused_keeps_default = frame.set_param(slot, *value);
            }
        }
        self.program.evaluate(event, &mut frame)?;
        let pose = blended(input, frame.pose(), instance.weight);
        Ok(Evaluated { pose, frame })
    }
}

/// Each animatable control of `rig` and its initial value in `program`.
fn animatable(rig: &Rig, program: &RigProgram) -> BTreeMap<String, Value> {
    let frame = program.frame();
    rig.controls
        .iter()
        .filter(|(_, control)| control.animatable)
        .filter_map(|(name, _)| Some((name.clone(), frame.control(program.control(name)?)?)))
        .collect()
}

/// Whether a weight lets the rig change anything.
fn has_weight(weight: f32) -> bool {
    !weight.is_nan() && weight > 0.0
}

/// `solved` over `input` by `weight`: `input` at 0 or less (or NaN), `solved` itself at 1 or more.
fn blended(input: &Pose, solved: &Pose, weight: f32) -> Pose {
    if !has_weight(weight) {
        return input.clone();
    }
    if weight >= 1.0 {
        return solved.clone();
    }
    let bones = input
        .bones
        .iter()
        .zip(&solved.bones)
        .map(|(a, b)| blend_transform(a, b, weight))
        .collect();
    Pose {
        bones,
        properties: Vec::new(),
    }
}

/// BLAKE3 hex of `rig`'s canonical text.
pub fn rig_hash(rig: &Rig) -> String {
    let text = write_rig(rig).unwrap_or_default();
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// Rigs bound per (rig, skin), sorted, and the world their probes cast into.
#[derive(Default, Clone)]
pub struct RigLibrary {
    rigs: BTreeMap<(AssetRef, AssetRef), Arc<BoundRig>>,
    world: Option<Arc<dyn RigWorld>>,
}

impl std::fmt::Debug for RigLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RigLibrary")
            .field("rigs", &self.rigs.keys().collect::<Vec<_>>())
            .field("world", &self.world.is_some())
            .finish()
    }
}

/// What loading skipped, one line each (the entities keep their input pose).
pub type Problems = Vec<String>;

/// Where a library gets the skeleton of a skin (e.g. the play world's `AnimLibrary`, else the
/// asset database).
pub type SkeletonSource<'a> =
    dyn FnMut(&mut AssetDb, &AssetRef) -> Result<Arc<Skeleton>, String> + 'a;

impl RigLibrary {
    /// An empty library.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `bound` for `rig` on `skin`.
    pub fn insert(&mut self, rig: AssetRef, skin: AssetRef, bound: BoundRig) {
        self.rigs.insert((rig, skin), Arc::new(bound));
    }

    /// The rig `rig` bound to `skin`'s skeleton.
    pub fn get(&self, rig: &AssetRef, skin: &AssetRef) -> Option<&Arc<BoundRig>> {
        self.rigs.get(&(rig.clone(), skin.clone()))
    }

    /// Every (rig, skin) pair, sorted.
    pub fn pairs(&self) -> impl Iterator<Item = &(AssetRef, AssetRef)> {
        self.rigs.keys()
    }

    /// Lets the rigs' `GroundProbe`s cast into `world` (e.g. the play session's physics).
    pub fn set_world(&mut self, world: Option<Arc<dyn RigWorld>>) {
        self.world = world;
    }

    /// The world probes cast into, if any.
    pub fn world(&self) -> Option<&Arc<dyn RigWorld>> {
        self.world.as_ref()
    }

    /// Whether nothing is loaded.
    pub fn is_empty(&self) -> bool {
        self.rigs.is_empty()
    }

    /// Loads and binds every pair, taking skeletons from `skeleton`; failures are reported,
    /// never fatal.
    pub fn load(
        db: &mut AssetDb,
        pairs: &BTreeSet<(AssetRef, AssetRef)>,
        units: &dyn UnitCatalog,
        skeleton: &mut SkeletonSource<'_>,
    ) -> (Self, Problems) {
        let mut library = Self::new();
        let mut problems = Vec::new();
        let mut skeletons: BTreeMap<AssetRef, Option<Arc<Skeleton>>> = BTreeMap::new();
        for (rig_ref, skin) in pairs {
            let skel = skeletons
                .entry(skin.clone())
                .or_insert_with(|| match skeleton(db, skin) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        problems.push(format!("skin {skin}: {e}"));
                        None
                    }
                })
                .clone();
            let Some(skel) = skel else { continue };
            let bound = db
                .load::<Rig>(rig_ref, AssetKind::Rig)
                .map_err(|e| e.to_string())
                .and_then(|rig| BoundRig::compile(&rig, skel, units).map_err(|e| e.to_string()));
            match bound {
                Ok(bound) => library.insert(rig_ref.clone(), skin.clone(), bound),
                Err(e) => problems.push(format!("rig {rig_ref} on {skin}: {e}")),
            }
        }
        (library, problems)
    }
}

/// The (rig, skin) pair of every rigged skinned entity in `world`, with whether any of its
/// instances runs in Simulation mode.
pub fn rig_pairs(world: &World) -> BTreeMap<(AssetRef, AssetRef), bool> {
    let mut pairs: BTreeMap<(AssetRef, AssetRef), bool> = BTreeMap::new();
    for id in world.entity_ids_sorted() {
        if let (Some(instance), Some(skinned)) =
            (world.get::<RigInstance>(id), world.get::<Skinned>(id))
        {
            let simulation = pairs
                .entry((instance.rig.clone(), skinned.skin.clone()))
                .or_default();
            *simulation |= instance.is_simulation();
        }
    }
    pairs
}
