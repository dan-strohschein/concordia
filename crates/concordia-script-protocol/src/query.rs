//! World queries a run makes while it runs (M21 21.27): physics traces and overlaps (Unreal's
//! `LineTrace*ByChannel`, `Sweep*ByChannel`, `OverlapMultiByChannel`; Godot's `intersect_ray`
//! and `intersect_shape`), bone transforms (Unreal's `GetBoneTransform`/`GetSocketTransform`,
//! Godot's `get_bone_global_pose`), the pause state and clocks (M21 21.33), an imported texture's
//! texels (M21 21.29, Unreal's `FImage` source data, Godot's `Texture2D.get_image`) and data
//! documents (M21 21.34, Unreal's data assets loaded through `UAssetManager`, Godot's `load` of a
//! custom `Resource`). Answers come from state fixed before the run (the last physics step, the
//! last published pose, imported content), so a replay sees the same answers.
//!
//! Navigation (M21 21.37) projects points onto the navmesh and finds paths (Unreal's
//! `ProjectPointToNavigation` and `FindPathToLocationSynchronously`; Godot's
//! `NavigationServer3D.map_get_closest_point` and `map_get_path`) on the navmeshes built at play
//! start, and the wall-clock date (`FDateTime::Now`) is the session's recorded start plus its
//! real time, so a replay reads the same date.
//!
//! Engine modules provide [`TraceService`], [`BoneService`], [`TextureService`], [`DataService`]
//! and [`NavService`] through the play world's [`QueryServices`] resource; a backend hands its
//! module a [`WorldQuery`].

use std::sync::Arc;

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::asset::values::{MaterialInfo, MaterialValues};
use crate::asset::{MeshArrays, TextureImage};
use crate::data::DataDoc;
use crate::date::{DateTime, WallClock};
use crate::level::LevelInfo;
use crate::mesh::{MeshInfo, SkinInfo};
use crate::reference::AssetRef;
use crate::registry::{AssetEntry, AssetQuery};

/// A query's shape: a line, or a primitive swept or overlapped.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum QueryShape {
    /// A ray (traces only).
    Line,
    /// A sphere of this radius.
    Sphere(f32),
    /// A Y-up capsule: half the height of its cylinder part, and its radius.
    Capsule(f32, f32),
    /// A box of these half extents.
    Box(Vec3),
}

/// Which bodies a query sees: physics layers (Unreal's channel / object types), body kinds and
/// ignored entities (`FCollisionQueryParams::AddIgnoredActor`, Godot's `exclude`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryFilter {
    /// Bit `n` set: layer `n` is seen.
    pub layers: u16,
    /// Bit `n` set: objects in per-object group `n` are seen (M21 21.97; Godot's query
    /// `collision_mask`); an object without groups is in every group.
    #[serde(default = "every_group")]
    pub groups: u32,
    /// Entities never hit.
    pub ignore: Vec<EntityId>,
    /// Bodies that aren't sensors.
    pub solids: bool,
    /// Sensors (Godot's `collide_with_areas`).
    pub sensors: bool,
    /// Characters' capsules.
    pub characters: bool,
    /// On a server: find moving bodies where this player saw them (M22 22.3c, lag compensation);
    /// the query errs when that is longer ago than `[net] rewind_cap_ms`.
    #[serde(default)]
    pub seen_by: Option<u16>,
}

impl Default for QueryFilter {
    /// Every layer, solids and characters (Godot's query defaults).
    fn default() -> Self {
        Self {
            layers: u16::MAX,
            groups: u32::MAX,
            ignore: Vec::new(),
            solids: true,
            sensors: false,
            characters: true,
            seen_by: None,
        }
    }
}

/// Every per-object group (an old filter's groups).
fn every_group() -> u32 {
    u32::MAX
}

/// A trace: `shape` moved from `start` to `end`; the nearest hit, or with `multi` every body's
/// nearest, by distance then entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceQuery {
    /// What moves.
    pub shape: QueryShape,
    /// Where it starts.
    pub start: Vec3,
    /// Where it ends.
    pub end: Vec3,
    /// The shape's rotation (ignored for lines).
    pub rotation: Quat,
    /// What it sees.
    pub filter: QueryFilter,
    /// Every body's nearest hit.
    pub multi: bool,
}

/// An overlap: the entities `shape` at `at` touches, in entity order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlapQuery {
    /// The shape (not a line).
    pub shape: QueryShape,
    /// Its centre.
    pub at: Vec3,
    /// Its rotation.
    pub rotation: Quat,
    /// What it sees.
    pub filter: QueryFilter,
}

/// A trace hit (Unreal's `FHitResult`): distance 0 started inside the body.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TraceHit {
    /// The entity hit.
    pub entity: EntityId,
    /// World-space contact point.
    pub position: Vec3,
    /// Surface normal there.
    pub normal: Vec3,
    /// Distance travelled to the hit.
    pub distance: f32,
}

/// The space a bone transform is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BoneSpace {
    /// Relative to the posed entity (Unreal's component space, Godot's skeleton "global" pose).
    #[default]
    Component,
    /// In the world.
    World,
}

/// A bone transform: translation, rotation, scale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BonePose {
    /// Position.
    pub translation: Vec3,
    /// Orientation.
    pub rotation: Quat,
    /// Scale.
    pub scale: Vec3,
}

/// Physics queries an engine module answers.
pub trait TraceService: Send + Sync {
    /// The hits of a trace.
    fn trace(&self, query: &TraceQuery) -> Result<Vec<TraceHit>, String>;
    /// The entities a shape overlaps.
    fn overlap(&self, query: &OverlapQuery) -> Result<Vec<EntityId>, String>;
}

/// Bone transforms an engine module answers.
pub trait BoneService: Send + Sync {
    /// Bone `bone` of posed entity `entity`, in `space`.
    fn bone(&self, entity: EntityId, bone: &str, space: BoneSpace) -> Result<BonePose, String>;
}

/// Imported textures' texels (M21 21.29): the baked import artifact, never a GPU readback.
pub trait TextureService: Send + Sync {
    /// Mip 0 of texture `reference` (`asset:…` or `builtin:…`).
    fn texture(&self, reference: &str) -> Result<TextureImage, String>;
}

/// Project content for scripts, fixed during play: data documents (M21 21.34; imported or
/// hand-written `.data.ron` files), the asset registry and text assets (M21 21.36).
pub trait DataService: Send + Sync {
    /// The data document `reference` names: its project path (`port/data/sword.data.ron`) or the
    /// path it was imported from (`res://items/sword.tres`, with or without the scheme).
    fn data(&self, reference: &str) -> Result<DataDoc, String>;
    /// The registered assets `query` lists (M21 21.36), sorted by source.
    fn assets(&self, query: &AssetQuery) -> Result<Vec<AssetEntry>, String>;
    /// Text asset `reference` (M21 21.36): the path it was imported from (`res://quests/a.qst`)
    /// or its project path; project content only.
    fn text(&self, reference: &str) -> Result<String, String>;
    /// The asset `reference` names (M21 21.39, a soft object path resolved): the path it was
    /// imported from (`res://ui/icon.png`) or its project path, with an optional `#sub-asset`.
    fn asset_ref(&self, reference: &str) -> Result<AssetRef, String>;
}

/// Imported meshes' bounds, surfaces and streams (M21 21.39), read from import artifacts.
pub trait MeshService: Send + Sync {
    /// What `reference` holds: a whole model's mesh surfaces, one mesh's surfaces
    /// (`#mesh/<name>`), one surface (`#mesh/<name>/<part>`) or a built-in mesh.
    fn mesh(&self, reference: &AssetRef) -> Result<MeshInfo, String>;
    /// One surface's vertex streams and indices (`reference` names a single mesh).
    fn mesh_arrays(&self, reference: &AssetRef) -> Result<MeshArrays, String>;
    /// A skin's binds (M21 21.50; `reference` is a `Skinned` entity's skin).
    fn skin(&self, reference: &AssetRef) -> Result<SkinInfo, String>;
}

/// Materials' parameter values (M21 21.49): imported and built-in materials from their
/// artifacts, transient material instances as the last applied asset commands left them.
pub trait MaterialService: Send + Sync {
    /// Material `reference`'s parameters with their current values.
    fn values(&self, reference: &AssetRef) -> Result<MaterialValues, String>;
    /// What material `reference` instances (M21 21.61).
    fn info(&self, reference: &AssetRef) -> Result<MaterialInfo, String> {
        Err(format!(
            "{reference}: material info reads aren't available here"
        ))
    }
}

/// A path on the navmesh (Unreal's `UNavigationPath`: `PathPoints`, `IsPartial`,
/// `GetPathLength`; Godot's `map_get_path`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NavRoute {
    /// Corner points from the snapped start to the snapped end (or the closest reachable point).
    pub points: Vec<Vec3>,
    /// The goal isn't reachable; the path ends at the closest reachable point.
    pub partial: bool,
    /// Length in meters.
    pub length: f32,
}

/// Navigation queries an engine module answers (M21 21.37).
pub trait NavService: Send + Sync {
    /// The nearest navmesh point within `extent` (half extents; `None`: the navmesh's own search
    /// box) of `point`, on any volume's navmesh; `None` when nothing is that close.
    fn project(&self, point: Vec3, extent: Option<Vec3>) -> Result<Option<Vec3>, String>;
    /// A path from `from` to `to` on the navmesh under `from`.
    fn path(&self, from: Vec3, to: Vec3) -> Result<NavRoute, String>;
}

/// Checks a navigation query's inputs: finite points, and an extent of positive finite sizes.
pub fn check_nav(points: &[Vec3], extent: Option<Vec3>) -> Result<(), String> {
    if let Some(p) = points.iter().find(|p| !p.is_finite()) {
        return Err(format!("navigation points must be finite, got {p:?}"));
    }
    match extent {
        Some(e) if !(e.is_finite() && e.min_element() > 0.0) => Err(format!(
            "a navigation query extent needs positive finite half sizes, got {e:?}"
        )),
        _ => Ok(()),
    }
}

/// The play world's query services (a resource each engine module fills at play start).
#[derive(Clone, Default)]
pub struct QueryServices {
    /// Traces and overlaps (the physics module).
    pub traces: Option<Arc<dyn TraceService>>,
    /// Bone transforms (the animation module).
    pub bones: Option<Arc<dyn BoneService>>,
    /// Imported textures' texels (the assets module).
    pub textures: Option<Arc<dyn TextureService>>,
    /// Data documents, the asset registry and text assets (the assets module).
    pub data: Option<Arc<dyn DataService>>,
    /// Navigation (the nav module).
    pub nav: Option<Arc<dyn NavService>>,
    /// Imported meshes (the assets module).
    pub meshes: Option<Arc<dyn MeshService>>,
    /// Material parameter values (the assets module, M21 21.49).
    pub materials: Option<Arc<dyn MaterialService>>,
}

impl std::fmt::Debug for QueryServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueryServices")
            .field("traces", &self.traces.is_some())
            .field("bones", &self.bones.is_some())
            .field("textures", &self.textures.is_some())
            .field("data", &self.data.is_some())
            .field("nav", &self.nav.is_some())
            .field("meshes", &self.meshes.is_some())
            .field("materials", &self.materials.is_some())
            .finish()
    }
}

/// What a module may ask the world during one run.
pub trait WorldQuery: Send + Sync {
    /// The hits of a trace.
    fn trace(&self, query: &TraceQuery) -> Result<Vec<TraceHit>, String>;
    /// The entities a shape overlaps.
    fn overlap(&self, query: &OverlapQuery) -> Result<Vec<EntityId>, String>;
    /// A bone's transform.
    fn bone(&self, entity: EntityId, bone: &str, space: BoneSpace) -> Result<BonePose, String>;
    /// Whether the game is paused.
    fn paused(&self) -> bool;
    /// Mip 0 of an imported texture.
    fn texture(&self, reference: &str) -> Result<TextureImage, String>;
    /// The play world's clocks as the tick began (M21 21.33); `None` where the backend can't
    /// carry them.
    fn clock(&self) -> Option<GameClock>;
    /// A data document.
    fn data(&self, reference: &str) -> Result<DataDoc, String>;
    /// The registered assets a query lists (M21 21.36).
    fn assets(&self, query: &AssetQuery) -> Result<Vec<AssetEntry>, String>;
    /// A text asset (M21 21.36).
    fn text(&self, reference: &str) -> Result<String, String>;
    /// The play world's level as the tick began (M21 21.35); `None` where the backend can't
    /// carry it.
    fn level(&self) -> Option<LevelInfo>;
    /// The nearest navmesh point to `point` within `extent` (M21 21.37).
    fn nav_project(&self, point: Vec3, extent: Option<Vec3>) -> Result<Option<Vec3>, String>;
    /// A navmesh path (M21 21.37).
    fn nav_path(&self, from: Vec3, to: Vec3) -> Result<NavRoute, String>;
    /// The wall-clock date as the tick began (M21 21.37): the session's recorded start plus its
    /// real time; `None` where the backend can't carry it or it isn't seeded yet.
    fn date_time(&self) -> Option<DateTime>;
    /// The machine the session runs on (M21 21.58), once seeded; `None` where the backend can't
    /// carry it.
    fn machine(&self) -> Option<crate::report::MachineFacts> {
        None
    }
    /// The asset a soft path names (M21 21.39).
    fn asset_ref(&self, reference: &str) -> Result<AssetRef, String>;
    /// An imported mesh's bounds and surfaces (M21 21.39).
    fn mesh(&self, reference: &AssetRef) -> Result<MeshInfo, String>;
    /// One mesh surface's streams (M21 21.39).
    fn mesh_arrays(&self, reference: &AssetRef) -> Result<MeshArrays, String>;
    /// A material's parameter values (M21 21.49).
    fn material_values(&self, reference: &AssetRef) -> Result<MaterialValues, String>;
    /// What a material instances: its parent and base (M21 21.61).
    fn material_info(&self, reference: &AssetRef) -> Result<MaterialInfo, String> {
        Err(format!(
            "{reference}: material info reads aren't available here"
        ))
    }
    /// A skin's binds (M21 21.50).
    fn skin(&self, reference: &AssetRef) -> Result<SkinInfo, String> {
        Err(format!("{reference}: skin reads aren't available here"))
    }
    /// Whether entity `id` is in the play world as the phase began (M21 21.109; Godot's
    /// `is_instance_valid`, Unreal's `IsValid`); `None` where the backend can't carry it.
    fn entity_exists(&self, id: EntityId) -> Option<bool> {
        let _ = id;
        None
    }
}

/// The play world's entity ids at one moment, sorted (M21 21.109): what `entity_exists` reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveEntities(Vec<EntityId>);

impl LiveEntities {
    /// The set of `ids` (any order; duplicates dropped).
    pub fn new(mut ids: Vec<EntityId>) -> Self {
        ids.sort_unstable();
        ids.dedup();
        Self(ids)
    }

    /// Whether `id` is in the set.
    pub fn contains(&self, id: EntityId) -> bool {
        self.0.binary_search(&id).is_ok()
    }

    /// How many ids it holds.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The play world's clocks as a tick began (M21 21.33), Unreal's split: game time is dilated and
/// stops while paused (`GetTimeSeconds`), unpaused time is dilated and runs while paused
/// (`GetUnpausedTimeSeconds`), real time is neither (`GetRealTimeSeconds`). Real time sums the
/// unscaled fixed steps rather than reading the wall clock, so a replay sees the same values.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct GameClock {
    /// Dilated seconds of unpaused ticks.
    pub game_time: f64,
    /// Dilated seconds of every tick.
    pub unpaused_time: f64,
    /// Unscaled seconds of every tick.
    pub real_time: f64,
    /// Unscaled seconds per tick (Unreal's undilated `FApp::GetDeltaTime`).
    pub real_dt: f32,
    /// The global time dilation (1 normal, 0 frozen; Godot's `Engine.time_scale`).
    pub time_dilation: f32,
}

impl GameClock {
    /// Real time in whole milliseconds (Godot's `Time.get_ticks_msec`).
    pub fn ticks_msec(&self) -> u64 {
        whole(self.real_time * 1e3)
    }

    /// Real time in whole microseconds (Godot's `Time.get_ticks_usec`).
    pub fn ticks_usec(&self) -> u64 {
        whole(self.real_time * 1e6)
    }
}

/// `x` rounded to the nearest whole number, 0 when negative or not finite.
fn whole(x: f64) -> u64 {
    match x.is_finite() && x > 0.0 {
        true => x.round() as u64,
        false => 0,
    }
}

/// No world: every query fails (a backend that can't carry queries).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoWorld;

const NO_WORLD: &str = "world queries need a backend that carries them (WASM or in-process)";

impl WorldQuery for NoWorld {
    fn trace(&self, _: &TraceQuery) -> Result<Vec<TraceHit>, String> {
        Err(NO_WORLD.into())
    }

    fn overlap(&self, _: &OverlapQuery) -> Result<Vec<EntityId>, String> {
        Err(NO_WORLD.into())
    }

    fn bone(&self, _: EntityId, _: &str, _: BoneSpace) -> Result<BonePose, String> {
        Err(NO_WORLD.into())
    }

    fn paused(&self) -> bool {
        false
    }

    fn texture(&self, _: &str) -> Result<TextureImage, String> {
        Err(NO_WORLD.into())
    }

    fn clock(&self) -> Option<GameClock> {
        None
    }

    fn data(&self, _: &str) -> Result<DataDoc, String> {
        Err(NO_WORLD.into())
    }

    fn assets(&self, _: &AssetQuery) -> Result<Vec<AssetEntry>, String> {
        Err(NO_WORLD.into())
    }

    fn text(&self, _: &str) -> Result<String, String> {
        Err(NO_WORLD.into())
    }

    fn level(&self) -> Option<LevelInfo> {
        None
    }

    fn nav_project(&self, _: Vec3, _: Option<Vec3>) -> Result<Option<Vec3>, String> {
        Err(NO_WORLD.into())
    }

    fn nav_path(&self, _: Vec3, _: Vec3) -> Result<NavRoute, String> {
        Err(NO_WORLD.into())
    }

    fn date_time(&self) -> Option<DateTime> {
        None
    }

    fn asset_ref(&self, _: &str) -> Result<AssetRef, String> {
        Err(NO_WORLD.into())
    }

    fn mesh(&self, _: &AssetRef) -> Result<MeshInfo, String> {
        Err(NO_WORLD.into())
    }

    fn mesh_arrays(&self, _: &AssetRef) -> Result<MeshArrays, String> {
        Err(NO_WORLD.into())
    }

    fn material_values(&self, _: &AssetRef) -> Result<MaterialValues, String> {
        Err(NO_WORLD.into())
    }

    fn material_info(&self, _: &AssetRef) -> Result<MaterialInfo, String> {
        Err(NO_WORLD.into())
    }

    fn skin(&self, _: &AssetRef) -> Result<SkinInfo, String> {
        Err(NO_WORLD.into())
    }
}

/// The host's answers for one run: the play world's services, its pause state and clocks.
#[derive(Debug, Clone, Default)]
pub struct HostWorld {
    /// The services.
    pub services: QueryServices,
    /// Whether the game is paused.
    pub paused: bool,
    /// The clocks as the tick began.
    pub clock: GameClock,
    /// The level as the tick began.
    pub level: LevelInfo,
    /// The session's wall-clock start, once seeded (M21 21.37).
    pub wall_clock: Option<WallClock>,
    /// The machine facts, once seeded (M21 21.58).
    pub machine: Option<crate::report::MachineFacts>,
    /// The play world's entities as the phase began (M21 21.109).
    pub entities: Option<Arc<LiveEntities>>,
}

impl WorldQuery for HostWorld {
    fn trace(&self, query: &TraceQuery) -> Result<Vec<TraceHit>, String> {
        traces(&self.services)?.trace(query)
    }

    fn overlap(&self, query: &OverlapQuery) -> Result<Vec<EntityId>, String> {
        traces(&self.services)?.overlap(query)
    }

    fn bone(&self, entity: EntityId, bone: &str, space: BoneSpace) -> Result<BonePose, String> {
        match &self.services.bones {
            Some(bones) => bones.bone(entity, bone, space),
            None => Err("bone queries need the animation module ([anim])".into()),
        }
    }

    fn paused(&self) -> bool {
        self.paused
    }

    fn texture(&self, reference: &str) -> Result<TextureImage, String> {
        match &self.services.textures {
            Some(textures) => textures.texture(reference),
            None => Err("texture reads need the assets module ([assets])".into()),
        }
    }

    fn clock(&self) -> Option<GameClock> {
        Some(self.clock)
    }

    fn data(&self, reference: &str) -> Result<DataDoc, String> {
        content(&self.services)?.data(reference)
    }

    fn assets(&self, query: &AssetQuery) -> Result<Vec<AssetEntry>, String> {
        content(&self.services)?.assets(query)
    }

    fn text(&self, reference: &str) -> Result<String, String> {
        content(&self.services)?.text(reference)
    }

    fn level(&self) -> Option<LevelInfo> {
        Some(self.level.clone())
    }

    fn nav_project(&self, point: Vec3, extent: Option<Vec3>) -> Result<Option<Vec3>, String> {
        check_nav(&[point], extent)?;
        nav(&self.services)?.project(point, extent)
    }

    fn nav_path(&self, from: Vec3, to: Vec3) -> Result<NavRoute, String> {
        check_nav(&[from, to], None)?;
        nav(&self.services)?.path(from, to)
    }

    fn date_time(&self) -> Option<DateTime> {
        self.wall_clock.map(|w| w.at(self.clock.real_time))
    }

    fn machine(&self) -> Option<crate::report::MachineFacts> {
        self.machine.clone()
    }

    fn entity_exists(&self, id: EntityId) -> Option<bool> {
        self.entities.as_ref().map(|e| e.contains(id))
    }

    fn asset_ref(&self, reference: &str) -> Result<AssetRef, String> {
        content(&self.services)?.asset_ref(reference)
    }

    fn mesh(&self, reference: &AssetRef) -> Result<MeshInfo, String> {
        meshes(&self.services)?.mesh(reference)
    }

    fn mesh_arrays(&self, reference: &AssetRef) -> Result<MeshArrays, String> {
        meshes(&self.services)?.mesh_arrays(reference)
    }

    fn material_values(&self, reference: &AssetRef) -> Result<MaterialValues, String> {
        match &self.services.materials {
            Some(materials) => materials.values(reference),
            None => Err("material reads need the assets module ([assets])".into()),
        }
    }

    fn material_info(&self, reference: &AssetRef) -> Result<MaterialInfo, String> {
        match &self.services.materials {
            Some(materials) => materials.info(reference),
            None => Err("material reads need the assets module ([assets])".into()),
        }
    }

    fn skin(&self, reference: &AssetRef) -> Result<SkinInfo, String> {
        meshes(&self.services)?.skin(reference)
    }
}

fn meshes(services: &QueryServices) -> Result<&dyn MeshService, String> {
    services
        .meshes
        .as_deref()
        .ok_or_else(|| "mesh reads need the assets module ([assets])".into())
}

fn nav(services: &QueryServices) -> Result<&dyn NavService, String> {
    services
        .nav
        .as_deref()
        .ok_or_else(|| "navigation queries need the nav module ([nav]) and a NavMeshVolume".into())
}

fn content(services: &QueryServices) -> Result<&dyn DataService, String> {
    services
        .data
        .as_deref()
        .ok_or_else(|| "data, asset and text reads need the assets module ([assets])".into())
}

fn traces(services: &QueryServices) -> Result<&dyn TraceService, String> {
    services
        .traces
        .as_deref()
        .ok_or_else(|| "traces need the physics module ([physics])".into())
}
