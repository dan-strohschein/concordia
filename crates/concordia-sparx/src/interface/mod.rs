//! Data interfaces (ADR-0243): small typed hooks from particle modules into the world.
//!
//! A [`DataInterface`] has a name, a version, a Slang API (the declarations the codegen includes
//! once per kernel whose modules name it), reflected docs for what it offers, its requirements, a
//! [`DataInterface::bind`] from one instance's [`FrameInputs`] to an [`InterfaceBinding`] (words
//! and resources, which `concordia-render::sparx::bind` turns into one buffer per dispatch), and a
//! CPU mirror (the test oracle). A new interface implements the trait; the codegen never changes
//! for it ([`InterfaceRegistry::kernel_inputs`] feeds every API through the same seam).
//!
//! **How a kernel reaches its bindings.** The kernel's interfaces, in name order, get slots
//! 0, 1, …; each interface's API is included between `#define SPARX_INTERFACE_SLOT <k>u` and
//! `#undef SPARX_INTERFACE_SLOT`, so it can name its own slot without the codegen knowing it.
//! `SparxCtx::interfaces` is the bindless index of the dispatch's interface buffer and
//! `SparxCtx::instance` the instance; [`pack_table`] lays the buffer out: a header of
//! `instances × slots` word offsets (`header[instance * slots + slot]`), then each record.
//! `sparx_interface(ctx, slot)` returns a pointer to the record.
//!
//! ```
//! use concordia_sparx::interface::InterfaceRegistry;
//! let registry = InterfaceRegistry::builtins();
//! assert_eq!(
//!     registry.names().collect::<Vec<_>>(),
//!     ["curve", "game_params", "scene_depth", "scene_sdf", "texture", "transform"]
//! );
//! ```

mod curve;
mod game_params;
mod scene_depth;
mod scene_sdf;
mod texture;
mod transform;

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::sync::Arc;

use concordia_core::math::{Mat4, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

pub use curve::{
    CURVE_LUT_SIZE, Curve, CurveError, CurveInterface, CurveKey, CurveLut, CurveMirror,
    CurveResolver, NoCurveAssets, bake_curve, curve_lut_cached, parse_curve,
};
pub use game_params::{
    BindError, GameParamsInterface, GameParamsMirror, bound_value, check_bind_path, read_bound_json,
};
pub use scene_depth::{DepthImage, SceneDepthInputs, SceneDepthInterface, SceneDepthMirror};
pub use scene_sdf::{SDF_FAR, SceneSdfInterface, SceneSdfMirror, SdfClipLevel, SdfClipmapInputs};
pub use texture::{CpuImage, TextureInterface, TextureMirror};
pub use transform::{TransformHistory, TransformInterface, TransformMirror, affine_rows};

use crate::codegen::InterfaceCode;
use crate::format::{Effect, Emitter, ModuleUse, ParamValue, Value};

/// The define naming an interface's slot while its Slang API is included.
pub const SLOT_DEFINE: &str = "SPARX_INTERFACE_SLOT";

/// What an interface needs from the engine besides its inputs.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum Requirement {
    /// Photon's global signed distance field clipmap (M9 9.2).
    SdfClipmap,
}

impl Requirement {
    /// What the requirement is, for diagnostics.
    pub fn describe(self) -> &'static str {
        match self {
            Self::SdfClipmap => {
                "the global distance field clipmap (M9 9.2), which needs Photon's GI on"
            }
        }
    }
}

/// One function or value an interface's Slang API offers (reflected, served with the schema).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct InterfaceParam {
    /// The Slang name.
    pub name: String,
    /// Its Slang signature.
    pub signature: String,
    /// What it gives.
    pub doc: String,
}

/// A resource a binding names; `concordia-render::sparx::bind` turns each into a bindless index.
#[derive(Debug, Clone, PartialEq)]
pub enum ResourceRef {
    /// Last frame's depth (a 2D texture, depth in `r`).
    SceneDepth,
    /// The SDF clipmap's level records (`clipmap.slang`'s `clip_level` rows; a buffer).
    SdfClipmap,
    /// A 2D texture asset (`asset:<id>`), sampled through the bindless table.
    Texture(String),
    /// Bytes uploaded as a storage buffer once per `key` (a curve's LUT).
    Data {
        /// Identifies the bytes (the same key, the same bytes).
        key: String,
        /// The contents.
        bytes: Arc<Vec<u8>>,
    },
}

/// One 32-bit word of a binding: a constant or a resource's bindless index.
#[derive(Debug, Clone, PartialEq)]
pub enum BindingWord {
    /// A constant (`f32` as its bits).
    Word(u32),
    /// The bindless index of a resource.
    Resource(ResourceRef),
}

impl BindingWord {
    /// An `f32` constant.
    pub fn float(v: f32) -> Self {
        Self::Word(v.to_bits())
    }
}

/// One instance's record for one interface.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InterfaceBinding {
    /// The record's words, in the layout the interface's Slang API reads.
    pub words: Vec<BindingWord>,
}

impl InterfaceBinding {
    /// Appends a constant.
    pub fn word(&mut self, w: u32) -> &mut Self {
        self.words.push(BindingWord::Word(w));
        self
    }

    /// Appends an `f32`.
    pub fn float(&mut self, v: f32) -> &mut Self {
        self.words.push(BindingWord::float(v));
        self
    }

    /// Appends several `f32`s.
    pub fn floats(&mut self, vs: &[f32]) -> &mut Self {
        for v in vs {
            self.float(*v);
        }
        self
    }

    /// Appends a resource's index.
    pub fn resource(&mut self, r: ResourceRef) -> &mut Self {
        self.words.push(BindingWord::Resource(r));
        self
    }
}

/// A problem binding or mirroring an interface.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum InterfaceError {
    /// A requirement the frame doesn't meet.
    #[error("the `{interface}` data interface needs {}", requirement.describe())]
    Unmet {
        /// The interface.
        interface: String,
        /// What is missing.
        requirement: Requirement,
    },
    /// The inputs lack something the interface reads.
    #[error("the `{interface}` data interface has no {what} this frame")]
    Missing {
        /// The interface.
        interface: String,
        /// What is missing.
        what: String,
    },
    /// The emitter doesn't exist or an input is malformed.
    #[error("the `{interface}` data interface: {reason}")]
    Invalid {
        /// The interface.
        interface: String,
        /// Why.
        reason: String,
    },
}

/// One emitter instance's inputs for one frame, from extraction (ADR-0243 item 2: a function of
/// the frame's extracted inputs only).
#[derive(Debug, Clone, Copy)]
pub struct FrameInputs<'a> {
    /// The effect.
    pub effect: &'a Effect,
    /// The emitter's name in it.
    pub emitter: &'a str,
    /// The instance's own inputs.
    pub instance: &'a InstanceInputs,
    /// What every instance this frame shares.
    pub frame: &'a FrameData,
}

impl FrameInputs<'_> {
    /// The emitter, or an `Invalid` error naming `interface`.
    pub fn emitter(&self, interface: &str) -> Result<&Emitter, InterfaceError> {
        self.effect
            .emitters
            .get(self.emitter)
            .ok_or_else(|| InterfaceError::Invalid {
                interface: interface.to_owned(),
                reason: format!("the effect has no emitter `{}`", self.emitter),
            })
    }
}

/// An effect instance's inputs this frame.
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceInputs {
    /// The entity's world matrix this tick.
    pub world: Mat4,
    /// Its world matrix last tick (this tick's on the first).
    pub previous_world: Mat4,
    /// Seconds between the two ticks (0 on the first).
    pub tick_dt: f32,
    /// Transforms of entities passed as `Entity` parameters, by parameter name.
    pub entities: BTreeMap<String, Mat4>,
    /// The effect's parameters as this instance resolves them (defaults, overrides, bindings).
    pub params: BTreeMap<String, Value>,
}

impl Default for InstanceInputs {
    fn default() -> Self {
        Self {
            world: Mat4::IDENTITY,
            previous_world: Mat4::IDENTITY,
            tick_dt: 0.0,
            entities: BTreeMap::new(),
            params: BTreeMap::new(),
        }
    }
}

/// What the frame offers every instance.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameData {
    /// Last frame's depth and view-projection (none before the first frame).
    pub depth: Option<SceneDepthInputs>,
    /// The SDF clipmap (none with Photon off).
    pub sdf: Option<SdfClipmapInputs>,
    /// CPU copies of texture assets, for the CPU mirror only (the GPU samples the asset).
    pub textures: BTreeMap<String, CpuImage>,
    /// Curve assets (`asset:<id>` to their text), for `Curve` arguments naming assets.
    pub curves: BTreeMap<String, Curve>,
}

impl FrameData {
    /// The requirements this frame meets.
    pub fn provides(&self) -> BTreeSet<Requirement> {
        let mut out = BTreeSet::new();
        if self.sdf.is_some() {
            out.insert(Requirement::SdfClipmap);
        }
        out
    }
}

/// An interface's CPU mirror: the same API in Rust, for the CPU reference (a test oracle only).
/// Module mirrors downcast it to the interface's own type ([`MirrorSet::get`]).
pub trait InterfaceMirror: Any + Debug + Send + Sync {
    /// Itself, for downcasting.
    fn as_any(&self) -> &dyn Any;
}

/// The mirrors an emitter instance's module mirrors see, by interface name.
#[derive(Debug, Default)]
pub struct MirrorSet(BTreeMap<String, Box<dyn InterfaceMirror>>);

impl MirrorSet {
    /// Adds (or replaces) `name`'s mirror.
    pub fn insert(&mut self, name: impl Into<String>, mirror: Box<dyn InterfaceMirror>) {
        self.0.insert(name.into(), mirror);
    }

    /// `name`'s mirror as `T`, or `None` when absent or of another type.
    pub fn get<T: InterfaceMirror>(&self, name: &str) -> Option<&T> {
        self.0.get(name)?.as_any().downcast_ref::<T>()
    }

    /// The names held.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}

/// The contract every data interface follows (ADR-0243 item 1).
pub trait DataInterface: Debug + Send + Sync {
    /// The name modules give in their descriptor's `interfaces` (a Slang identifier).
    fn name(&self) -> &str;
    /// The version (part of every kernel key that includes the API).
    fn version(&self) -> u32;
    /// The Slang declarations modules call; they read their record through
    /// `sparx_interface(ctx, SPARX_INTERFACE_SLOT)` and take `SparxCtx` first.
    fn slang_api(&self) -> String;
    /// What the API offers, documented (reflected).
    fn params(&self) -> Vec<InterfaceParam>;
    /// What the engine must provide (none for most).
    fn requirements(&self) -> Vec<Requirement> {
        Vec::new()
    }
    /// The interface to suggest when this one is unavailable.
    fn fallback(&self) -> Option<&str> {
        None
    }
    /// One instance's record this frame.
    fn bind(&self, inputs: &FrameInputs) -> Result<InterfaceBinding, InterfaceError>;
    /// The CPU mirror for one instance this frame.
    fn cpu_mirror(&self, inputs: &FrameInputs) -> Result<Box<dyn InterfaceMirror>, InterfaceError>;
}

/// The data interfaces by name.
#[derive(Debug, Clone, Default)]
pub struct InterfaceRegistry(BTreeMap<String, Arc<dyn DataInterface>>);

impl InterfaceRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// The six built-ins (`transform`, `scene_depth`, `scene_sdf`, `curve`, `texture`,
    /// `game_params`).
    pub fn builtins() -> Self {
        let mut registry = Self::new();
        let all: [Arc<dyn DataInterface>; 6] = [
            Arc::new(TransformInterface),
            Arc::new(SceneDepthInterface),
            Arc::new(SceneSdfInterface),
            Arc::new(CurveInterface),
            Arc::new(TextureInterface),
            Arc::new(GameParamsInterface),
        ];
        for interface in all {
            registry.insert(interface);
        }
        registry
    }

    /// Adds (or replaces) an interface under its name.
    pub fn insert(&mut self, interface: Arc<dyn DataInterface>) -> &mut Self {
        self.0.insert(interface.name().to_owned(), interface);
        self
    }

    /// `name`'s interface.
    pub fn get(&self, name: &str) -> Option<&Arc<dyn DataInterface>> {
        self.0.get(name)
    }

    /// Every name, sorted.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// The names whose requirements `provided` meets.
    pub fn available(&self, provided: &BTreeSet<Requirement>) -> BTreeSet<String> {
        self.0
            .iter()
            .filter(|(_, i)| i.requirements().iter().all(|r| provided.contains(r)))
            .map(|(n, _)| n.clone())
            .collect()
    }

    /// The interfaces `provided` leaves unavailable, each with why and what to use instead.
    pub fn unavailable(&self, provided: &BTreeSet<Requirement>) -> BTreeMap<String, Unavailable> {
        self.0
            .iter()
            .filter_map(|(n, i)| {
                let missing: Vec<_> = i
                    .requirements()
                    .into_iter()
                    .filter(|r| !provided.contains(r))
                    .collect();
                (!missing.is_empty()).then(|| {
                    (
                        n.clone(),
                        Unavailable {
                            missing,
                            fallback: i.fallback().map(str::to_owned),
                        },
                    )
                })
            })
            .collect()
    }

    /// Every interface's Slang API, as the codegen takes it.
    pub fn kernel_inputs(&self) -> BTreeMap<String, InterfaceCode> {
        self.0
            .iter()
            .map(|(n, i)| (n.clone(), interface_code(i.as_ref())))
            .collect()
    }

    /// Mirrors of `names` for one instance, by name (unknown names are skipped).
    pub fn mirrors<'a>(
        &self,
        names: impl IntoIterator<Item = &'a str>,
        inputs: &FrameInputs,
    ) -> Result<MirrorSet, InterfaceError> {
        let mut set = MirrorSet::default();
        for name in names {
            if let Some(i) = self.get(name) {
                set.insert(name, i.cpu_mirror(inputs)?);
            }
        }
        Ok(set)
    }
}

/// Why an interface is unavailable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unavailable {
    /// The requirements not met.
    pub missing: Vec<Requirement>,
    /// The interface to use instead, if any.
    pub fallback: Option<String>,
}

/// An interface's API as the codegen includes it.
pub fn interface_code(interface: &dyn DataInterface) -> InterfaceCode {
    InterfaceCode {
        version: interface.version(),
        slang: interface.slang_api(),
    }
}

/// The resources an emitter's arguments name, each once in first-use order (Spawn stack, then
/// Update): their position is the slot `Curve` and `Texture` arguments pass to the API.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmitterResources {
    /// The curves (`Curve(..)` text or `asset:<id>`).
    pub curves: Vec<String>,
    /// The textures (`asset:<id>`).
    pub textures: Vec<String>,
}

impl EmitterResources {
    /// The resources of `emitter`'s arguments.
    pub fn of(emitter: &Emitter) -> Self {
        let mut out = Self::default();
        let stacks: [&[ModuleUse]; 2] = [&emitter.spawn_stack, &emitter.update_stack];
        for module in stacks.into_iter().flatten() {
            for arg in module.args.values() {
                match arg {
                    ParamValue::Curve(c) if !out.curves.contains(c) => out.curves.push(c.clone()),
                    ParamValue::Texture(t) if !out.textures.contains(t) => {
                        out.textures.push(t.clone())
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// The slot of curve `c`.
    pub fn curve_slot(&self, c: &str) -> Option<usize> {
        self.curves.iter().position(|x| x == c)
    }

    /// The slot of texture `t`.
    pub fn texture_slot(&self, t: &str) -> Option<usize> {
        self.textures.iter().position(|x| x == t)
    }
}

/// The dispatch's interface buffer: `header[instance * slots.len() + slot]` is the word offset
/// of that record; the records follow the header. `records[instance][slot]` must hold one
/// binding per slot for every instance.
pub fn pack_table(
    slots: usize,
    records: &[Vec<InterfaceBinding>],
) -> Result<Vec<BindingWord>, String> {
    if let Some((i, r)) = records.iter().enumerate().find(|(_, r)| r.len() != slots) {
        return Err(format!(
            "instance {i} has {} interface records, the kernel {slots} slots",
            r.len()
        ));
    }
    let header = records.len() * slots;
    let mut out: Vec<BindingWord> = vec![BindingWord::Word(0); header];
    for (i, instance) in records.iter().enumerate() {
        for (k, binding) in instance.iter().enumerate() {
            let at = u32::try_from(out.len())
                .map_err(|_| "the interface buffer passes 2³² words".to_owned())?;
            out[i * slots + k] = BindingWord::Word(at);
            out.extend(binding.words.iter().cloned());
        }
    }
    Ok(out)
}

/// The words of a packed table with every resource given its bindless index by `index`.
pub fn resolve_table(
    table: &[BindingWord],
    mut index: impl FnMut(&ResourceRef) -> Result<u32, String>,
) -> Result<Vec<u32>, String> {
    table
        .iter()
        .map(|w| match w {
            BindingWord::Word(v) => Ok(*v),
            BindingWord::Resource(r) => index(r),
        })
        .collect()
}

/// `p` transformed by `m` as a point.
pub(crate) fn point(m: &Mat4, p: [f32; 3]) -> [f32; 3] {
    m.transform_point3(Vec3::from(p)).to_array()
}

/// Wraps a typed mirror for [`MirrorSet`].
macro_rules! mirror_any {
    ($t:ty) => {
        impl $crate::interface::InterfaceMirror for $t {
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
pub(crate) use mirror_any;
