//! The script protocol (ADR-0062): what a gameplay module declares and what it exchanges with
//! the engine each tick. Backends (WASM, native, in-process) are bindings of these types; the
//! WIT world `concordia:game/gameplay` is the WASM one.

use concordia_core::id::EntityId;
use concordia_reflect::TypeDesc;
use serde::{Deserialize, Serialize};

pub mod action;
pub mod anim;
pub mod asset;
pub mod audio;
pub mod body;
pub mod codec;
pub mod cursor;
pub mod data;
pub mod date;
pub mod edit;
mod ids;
pub mod input;
pub mod input_map;
pub mod level;
pub mod log;
pub mod mesh;
pub mod meta;
pub mod nav;
pub mod overlap;
pub mod overlay;
pub mod prefab;
pub mod query;
pub mod reference;
pub mod registry;
pub mod report;
pub mod save;
pub mod side;
pub mod subsystem;
pub mod tween;
pub mod ui;
mod validate;
pub mod vfx;

pub use anim::{
    AnimEvent, AnimFinished, AnimGraphPlayer, AnimMontage, AnimPlayer, BoneAttachment, BoneOffset,
    ClipLibrary, MontageEnded, QueuedClip,
};
pub use asset::{AssetCommand, AssetOp, AssetQueue, InstanceData, InstanceEdit, QueuedAsset};
pub use body::{BodyOp, BodyQueue, CollisionExceptions, MoveInput, SleepChanged, Teleport};
pub use cursor::{CursorOut, CursorOver, CursorOverEvents, NotPickable};
pub use date::{CivilTime, DateTime, WallClock};
pub use ids::{ID_BYTES, ids_from_bytes, ids_to_bytes, spawn_id};
pub use input_map::{InputMapEdit, InputMapOp};
pub use level::LevelInfo;
pub use log::LogLevel;
pub use mesh::{MeshInfo, MeshNode, MeshSurface, SkinBind, SkinInfo};
pub use meta::NodeMeta;
pub use overlap::{OverlapBegan, OverlapEnded, OverlapEvents};
pub use overlay::MaterialOverlay;
pub use prefab::{PrefabOverride, PrefabSpawn, SpawnTransform};
pub use query::{
    DataService, GameClock, HostWorld, MaterialService, MeshService, NavRoute, NavService, NoWorld,
    QueryServices, WorldQuery,
};
pub use reference::{AssetRef, AssetRefError};
pub use registry::{AssetEntry, AssetQuery, TEXT_CLASS, source_key};
pub use save::{AppliedSettings, QueuedSave, SAVE_CACHE, SaveCache, SaveOp, UserSettings};
pub use side::NetSide;
pub use subsystem::{Access, SubsystemDesc, SubsystemScope, lookup_access, subsystem_access};
pub use tween::{Timeline, TimelineTrack, Timelines, TweenBuilder, TweenControl, TweenOp};

/// The protocol's version; a module built against another major is refused.
pub const PROTOCOL_VERSION: u32 = 1;

/// A protocol violation: a malformed description or run output.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProtocolError {
    /// A description is malformed.
    #[error("invalid module description: {0}")]
    InvalidDesc(String),
    /// Packed entity ids are malformed.
    #[error("invalid entity ids: {0}")]
    InvalidIds(String),
    /// A native run envelope is malformed.
    #[error("invalid run envelope: {0}")]
    InvalidEnvelope(String),
}

/// A processing phase, in tick order (mirrors Terra's `Phase`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum Phase {
    /// Input and intent.
    PrePhysics,
    /// The physics step.
    Physics,
    /// Gameplay reacting to physics (the default).
    #[default]
    PostPhysics,
    /// End-of-tick bookkeeping.
    FrameEnd,
    /// Presentation-only state.
    Presentation,
    /// Once as play ends, not per tick (M21 21.111, ADR-0546; Unreal's `AActor::EndPlay`): when
    /// play stops and before a level travel tears the world down, so a processor can release
    /// what its scripts made (`ctx.release`) before the leak report.
    EndPlay,
}

/// A processor: phase, access by stable name, and order constraints.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProcessorDesc {
    /// Unique name (Terra's processor name).
    pub name: String,
    /// The phase it runs in.
    pub phase: Phase,
    /// Components read; every batch row has them. Side columns ([`Access`]) are named here too:
    /// `SaveCache`, `subsystem:<component>` and `lookup:<component>`.
    pub reads: Vec<String>,
    /// Components written; every batch row has them. `SaveCache` and `subsystem:<component>`
    /// may be written too.
    pub writes: Vec<String>,
    /// Components a row must also have (not delivered).
    pub with: Vec<String>,
    /// Components a row must not have.
    pub without: Vec<String>,
    /// Signals delivered to it.
    pub receives: Vec<String>,
    /// Processors that run before it (same phase).
    pub after: Vec<String>,
    /// Processors that run after it (same phase).
    pub before: Vec<String>,
    /// Which side of a networked session runs it (M22). Left out of JSON when `Both`, so older
    /// modules' descriptions (and their fingerprints) are unchanged.
    #[serde(default, skip_serializing_if = "NetSide::is_both")]
    pub side: NetSide,
}

/// A trait: components (with their type defaults) and the processors its entities need.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TraitDesc {
    /// Stable name, used in `.template.ron` files.
    pub name: String,
    /// Doc text.
    pub docs: String,
    /// Component names it adds.
    pub components: Vec<String>,
    /// Processors its entities need.
    pub requires: Vec<String>,
}

/// Everything a module declares.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ModuleDesc {
    /// Module name (the `script:<name>` actor).
    pub name: String,
    /// Module version (informational; reloads compare types, not this).
    pub version: u32,
    /// Helper types, registered first, in order.
    pub types: Vec<TypeDesc>,
    /// Component types.
    pub components: Vec<TypeDesc>,
    /// Signal types.
    pub signals: Vec<TypeDesc>,
    /// Traits.
    pub traits: Vec<TraitDesc>,
    /// Processors.
    pub processors: Vec<ProcessorDesc>,
    /// Components kept as singletons in the play world (M21 21.32). Left out of JSON when empty,
    /// so older modules' descriptions (and their fingerprints) are unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subsystems: Vec<SubsystemDesc>,
}

/// Simulation time and the processor's seed for one run.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct TickContext {
    /// The tick being simulated.
    pub tick: u64,
    /// Simulated seconds this tick.
    pub dt: f32,
    /// Simulated seconds since play started (paused ticks included; Unreal's unpaused time).
    pub time: f64,
    /// Derived from the session seed, the tick and the processor's name.
    pub seed: u64,
}

/// One component's values for every row, as a wire column.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Column {
    /// Component name.
    pub name: String,
    /// Wire bytes (`rows × stride` then the arena).
    pub data: Vec<u8>,
}

/// Delivered signals of one type, by entity then raise order.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SignalColumn {
    /// Signal type name.
    pub name: String,
    /// Target of each row.
    pub targets: Vec<EntityId>,
    /// Payloads as a wire column.
    pub data: Vec<u8>,
}

/// A processor's matches: ids, declared columns (reads then writes) and delivered signals.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Batch {
    /// Matching entities; row `i` is `ids[i]`.
    pub ids: Vec<EntityId>,
    /// One column per declared read or write.
    pub columns: Vec<Column>,
    /// One column per received signal type.
    pub signals: Vec<SignalColumn>,
}

impl Batch {
    /// The column of component `name`.
    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.name == name)
    }

    /// The delivered signals of type `name`.
    pub fn signal(&self, name: &str) -> Option<&SignalColumn> {
        self.signals.iter().find(|c| c.name == name)
    }
}

/// A command's target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    /// An existing entity.
    Entity(EntityId),
    /// The n-th spawn (`Spawn` or `SpawnTemplate`) of this run.
    Pending(u32),
}

impl From<EntityId> for Target {
    fn from(id: EntityId) -> Self {
        Self::Entity(id)
    }
}

/// One component or signal value: a one-row wire column.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Value {
    /// Type name.
    pub name: String,
    /// One-row wire bytes.
    pub data: Vec<u8>,
}

/// A structural change, applied at the end of the phase in plan order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Spawns an entity with these components.
    Spawn(Vec<Value>),
    /// Spawns an entity from the named template.
    SpawnTemplate(String),
    /// Inserts or replaces a component.
    Insert(Target, Value),
    /// Removes the named component.
    Remove(Target, String),
    /// Despawns an entity.
    Despawn(Target),
    /// Raises a signal (delivered next tick).
    Signal(Target, Value),
    /// Changes the play world's transient assets (M21 21.9; queued at the end of the phase in
    /// plan order). On WASM it crosses through the `assets` imports, not the `command` variant.
    /// Boxed: a mesh's streams make it far larger than the other commands.
    Asset(Box<AssetCommand>),
    /// Writes or deletes a save, or writes the settings (M21 21.26; the play world's save cache
    /// and the files change at the end of the phase in plan order). On WASM it crosses through
    /// the `save` imports.
    Save(save::SaveOp),
    /// Pauses or resumes the game at the end of the phase (M21 21.27; Unreal's `SetGamePaused`,
    /// Godot's `SceneTree.paused`). On WASM it crosses through `queries.set-paused`.
    SetPaused(bool),
    /// Sets the global time dilation from the next tick (M21 21.33; Unreal's
    /// `SetGlobalTimeDilation`, Godot's `Engine.time_scale`), clamped to 0..=20 as Unreal clamps
    /// it; NaN is refused. On WASM it crosses through `queries.set-time-dilation`.
    SetTimeDilation(f32),
    /// Puts settings into effect at the end of the phase without saving them (M21 21.33;
    /// Unreal's `ApplyNonResolutionSettings` and `ApplyResolutionSettings`, Godot's
    /// `Engine.max_fps` and `Viewport.scaling_3d_scale` writes). On WASM it crosses through
    /// `save.apply-settings`.
    ApplySettings(Box<save::UserSettings>),
    /// Travels to another level before the next tick (M21 21.35; Unreal's `OpenLevel`, Godot's
    /// `change_scene_to_file`): `scene` is a project-relative `.scene.ron` path, empty for the
    /// current level (a reload); `options` is the travel URL's (`?key=value`). On WASM it crosses
    /// through `queries.open-level`.
    OpenLevel {
        /// The scene, or empty for the current level.
        scene: String,
        /// The travel URL options.
        options: String,
    },
    /// Streams a scene's entities into the play world (`load`) or out of it before the next tick
    /// (M21 21.35; Unreal's `LoadStreamLevel`/`UnloadStreamLevel`). On WASM it crosses through
    /// `queries.stream-level`.
    StreamLevel {
        /// The project-relative `.scene.ron` path.
        scene: String,
        /// Load (or unload).
        load: bool,
    },
    /// Pushes a rigid body or changes what it ignores, at the end of the phase in plan order
    /// (M21 21.37; Unreal's `AddImpulse`/`AddForce`/`IgnoreActorWhenMoving`). On WASM it crosses
    /// through the `edits` imports.
    Body(body::BodyOp),
    /// Parents `child` under `parent`, or makes it a root (`None`), at the end of the phase (M21
    /// 21.37; UMG's `AddChild`, Godot's `add_child`/`reparent`). Either may be a pending spawn of
    /// this run. On WASM it crosses through `edits.set-parent`.
    SetParent {
        /// The entity moved.
        child: Target,
        /// Its new parent.
        parent: Option<Target>,
    },
    /// Moves `child` to sibling position `index` among the UI nodes under its parent, at the end
    /// of the phase (M21 21.109; Godot's `move_child`, UMG's `InsertChildAt`/`ShiftChild`):
    /// negative counts from the end (-1 last), past either end clamps; the siblings' `UiNode`
    /// orders are renumbered 0.. in their new order. On WASM it crosses through
    /// `edits.move-child`.
    MoveChild {
        /// The node moved.
        child: Target,
        /// Its new place among its siblings.
        index: i32,
    },
    /// Sets the play world's [`input::CursorMode`] at the end of the phase (M21 21.109; Godot's
    /// `Input.mouse_mode`, Unreal's `SetShowMouseCursor` and mouse lock). On WASM it crosses
    /// through `queries.set-cursor-mode`.
    SetCursorMode(input::CursorMode),
    /// Despawns an entity and every descendant (M21 21.37; a widget's `RemoveFromParent`, Godot's
    /// `queue_free`). On WASM it crosses through `edits.despawn-tree`.
    DespawnTree(Target),
    /// Merges a JSON patch (RFC 7396) into a component the entity has, at the end of the phase
    /// (M21 21.37; property writes on engine components a module has no type for, such as the
    /// camera's field of view). On WASM it crosses through `edits.patch`.
    Patch {
        /// The entity.
        target: Target,
        /// The component's registered name.
        component: String,
        /// A JSON object.
        patch: String,
    },
    /// Gives the run's `spawn`-th spawn the id [`spawn_id`]`(seed, spawn)`, which the module
    /// already uses (M21 21.38; Unreal's `SpawnActor` returning the actor). The host checks the
    /// id against the run's seed. On WASM it crosses through `edits.reserve-id`.
    ReserveId {
        /// Which spawn of the run (its `pending` index).
        spawn: u32,
        /// The id it gets.
        id: EntityId,
    },
    /// Fills a spawn (or entity) from a prefab or scene named by path and spawns the rest of its
    /// hierarchy at the end of the phase (M21 21.41; Unreal's deferred `SpawnActor` of a soft
    /// class path, Godot's `load(path).instantiate()`). On WASM it crosses through
    /// `edits.spawn-prefab`.
    SpawnPrefab(Box<PrefabSpawn>),
}

/// A run's effects: full columns written back to the batch rows, then commands.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RunOutput {
    /// Written columns (each a declared write, one row per batch id).
    pub writes: Vec<Column>,
    /// Commands, in recording order.
    pub commands: Vec<Command>,
}
