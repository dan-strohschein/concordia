//! Scenes, nodes, components and prefabs (with instances and overrides).

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::anim::{IxAnimatorRef, IxSkinBind};
use super::billboard::{IxBillboard, IxText3d};
use super::coords::IxTrs;
use super::document::IxMeshRef;
use super::effects::IxParticles;
use super::environment::IxEnvironment;
use super::light::{IxCamera, IxLight};
use super::mesh::IxCullBounds;
use super::nav::{IxNavAgent, IxNavArea, IxNavVolume};
use super::physics::{IxBody, IxCollider};
use super::script::IxScriptRef;
use super::terrain::IxTerrain;
use super::ui::IxUiElement;
use crate::id::IxId;

/// A physics object's per-object layer and mask bits (since 1.62).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxCollisionBits {
    /// The layers it is on, bit `n` for layer `n`.
    pub layers: u32,
    /// The layers it scans.
    pub mask: u32,
}

/// A level: a flat list of nodes linked by `parent`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxScene {
    /// Source-stable id.
    pub id: IxId,
    /// Display name (also the file name).
    pub name: String,
    /// Nodes, parents before children or in any order.
    #[serde(default)]
    pub nodes: Vec<IxNode>,
}

/// One object in a scene or prefab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxNode {
    /// Source-stable id, unique in its scene or prefab.
    pub id: IxId,
    /// Display name.
    pub name: String,
    /// Parent node (none: a root).
    #[serde(default)]
    pub parent: Option<IxId>,
    /// Local transform.
    #[serde(default)]
    pub transform: IxTrs,
    /// Whether the node is active (an inactive node lowers to `Inactive`, its subtree with it).
    #[serde(default = "yes")]
    pub active: bool,
    /// Whether the node is drawn (a hidden node lowers to `Hidden`, its subtree with it; since
    /// 1.11).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub visible: bool,
    /// Tags and groups.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Physics layer index.
    #[serde(default)]
    pub layer: Option<u32>,
    /// Per-object collision layer and mask bits (Godot's `collision_layer`/`collision_mask`;
    /// since 1.62): the engine collider's collision groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collision: Option<IxCollisionBits>,
    /// Whether the cursor picks the node's physics object (Godot's `input_ray_pickable`; since
    /// 1.62): false lowers to `NotPickable`.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub pickable: bool,
    /// Components, in source order.
    #[serde(default)]
    pub components: Vec<IxComponent>,
    /// Set when the node instances a prefab.
    #[serde(default)]
    pub prefab_instance: Option<IxPrefabInstance>,
    /// Instances the format importer already flattened this node out of, outermost first
    /// (e.g. Godot scene paths); provenance keeps them (since 1.1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instance_of: Vec<String>,
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

/// Everything a node can carry. `Unknown` keeps what nothing else expresses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[allow(
    clippy::large_enum_variant,
    reason = "components are data on the wire; reflection has no Box"
)]
pub enum IxComponent {
    /// A static mesh.
    MeshRenderer {
        /// The mesh.
        mesh: IxMeshRef,
        /// Materials per primitive (the engine draws one).
        #[serde(default)]
        materials: Vec<IxId>,
        /// Casts shadows.
        #[serde(default = "yes")]
        cast_shadows: bool,
    },
    /// A skinned mesh.
    SkinnedMesh {
        /// The mesh.
        mesh: IxMeshRef,
        /// Materials per primitive.
        #[serde(default)]
        materials: Vec<IxId>,
        /// The skeleton.
        #[serde(default)]
        skeleton: Option<IxId>,
        /// The skin sub-asset of a model mesh, e.g. `skin/0` (since 1.12).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skin: Option<IxMeshRef>,
        /// A data mesh's skin: its joints in vertex joint-index order (empty: every skeleton
        /// bone in order at rest; since 1.12).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        binds: Vec<IxSkinBind>,
    },
    /// Many copies of one mesh.
    InstancedMesh {
        /// The mesh.
        mesh: IxMeshRef,
        /// Materials per primitive.
        #[serde(default)]
        materials: Vec<IxId>,
        /// Each copy's transform, relative to the node.
        #[serde(default)]
        instances: Vec<IxTrs>,
        /// Each copy's linear colour, multiplying the vertex colour (empty: white; since 1.28).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        colors: Vec<[f32; 4]>,
        /// Each copy's four numbers of custom data (empty: zero; since 1.28).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        custom: Vec<[f32; 4]>,
        /// Casts shadows (since 1.28).
        #[serde(default = "yes")]
        cast_shadows: bool,
        /// How many of the first copies are drawn (none: all; since 1.28).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        visible: Option<u32>,
    },
    /// A light.
    Light(IxLight),
    /// A camera.
    Camera(IxCamera),
    /// A collision shape.
    Collider(IxCollider),
    /// A rigid body.
    RigidBody(IxBody),
    /// Overlap events on the node's trigger shapes (since 1.33).
    OverlapEvents(super::physics::IxOverlapEvents),
    /// A sound source.
    AudioSource {
        /// The sound asset.
        #[serde(default)]
        clip: Option<IxId>,
        /// Linear volume.
        #[serde(default = "one")]
        volume: f32,
        /// Loops.
        #[serde(default)]
        looping: bool,
        /// Positional (3D) sound.
        #[serde(default)]
        spatial: bool,
        /// Starts playing with the scene (since 1.3).
        #[serde(default)]
        autoplay: bool,
        /// The mixer bus (none: the engine's effects bus; since 1.3).
        #[serde(default)]
        bus: Option<String>,
        /// Playback-rate ratio (since 1.3).
        #[serde(default = "one")]
        pitch: f32,
        /// Full volume up to this distance, in document units (since 1.3).
        #[serde(default)]
        min_distance: Option<f64>,
        /// No quieter past this distance, in document units (since 1.3).
        #[serde(default)]
        max_distance: Option<f64>,
        /// The most plays at once (none: unlimited; since 1.3).
        #[serde(default)]
        max_instances: Option<u16>,
    },
    /// An animation player or controller.
    Animator(IxAnimatorRef),
    /// A terrain or landscape.
    Terrain(IxTerrain),
    /// A gameplay script.
    Script(IxScriptRef),
    /// A navmesh build volume (since 1.3).
    NavVolume(IxNavVolume),
    /// A navigation cost or block box (since 1.3).
    NavArea(IxNavArea),
    /// A navigation agent (since 1.3).
    NavAgent(IxNavAgent),
    /// The node's own culling bounds (since 1.68).
    CullBounds(IxCullBounds),
    /// A UI node (since 1.3).
    Ui(IxUiElement),
    /// A particle emitter (since 1.3).
    Particles(IxParticles),
    /// Fog and sky light (since 1.3).
    Environment(IxEnvironment),
    /// Values of the node's material's per-instance parameters (Godot's
    /// `instance_shader_parameters`; since 1.14).
    MaterialParams(concordia_assets::MaterialParams),
    /// A camera-facing textured quad (since 1.23).
    Billboard(IxBillboard),
    /// World-space text (since 1.23).
    Text3d(IxText3d),
    /// A decal (since 1.24).
    Decal(super::decal::IxDecal),
    /// A fog volume (since 1.26).
    FogVolume(super::fog_volume::IxFogVolume),
    /// Several emitters playing as one effect (since 1.27).
    ParticleSystem(super::effects::IxParticleSystem),
    /// A countdown timer (since 1.29).
    Timer(super::wiring::IxTimer),
    /// Where this node's signals go (since 1.29).
    SignalLinks(Vec<super::wiring::IxSignalLink>),
    /// How the node's subtree ticks while paused (since 1.31).
    PauseMode(super::wiring::IxPauseMode),
    /// A material drawn over the node's mesh (Godot's `material_overlay`; since 1.33).
    MaterialOverlay {
        /// The overlay material.
        material: IxId,
    },
    /// The node follows a bone (Godot's `BoneAttachment3D`; since 1.33).
    BoneAttachment(IxBoneAttachment),
    /// Named values on the node (Godot's `metadata/<name>`, Unreal's asset user data; since
    /// 1.39). Values are in [`super::IxScriptRef::field_values`]' form: node and resource
    /// references, dictionaries (since 1.49), arrays of them, or plain values.
    Meta(std::collections::BTreeMap<String, serde_json::Value>),
    /// A component no variant expresses, kept for the report and provenance.
    Unknown {
        /// The source type name, e.g. "GPUParticles3D".
        source_type: String,
        /// Its raw properties.
        #[serde(default)]
        raw: serde_json::Value,
    },
}

fn one() -> f32 {
    1.0
}

/// A node that follows a bone of a skeleton (since 1.33, M21 21.39).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxBoneAttachment {
    /// The skeleton (none: the node's parent's).
    #[serde(default)]
    pub skeleton: Option<IxId>,
    /// The bone's name.
    pub bone: String,
}

impl IxComponent {
    /// An `InstancedMesh` of `instances`, white, without custom data, every copy drawn.
    pub fn instanced_mesh(
        mesh: IxMeshRef,
        materials: Vec<IxId>,
        instances: Vec<IxTrs>,
        cast_shadows: bool,
    ) -> Self {
        Self::InstancedMesh {
            mesh,
            materials,
            instances,
            colors: Vec::new(),
            custom: Vec::new(),
            cast_shadows,
            visible: None,
        }
    }

    /// The variant name (report features and provenance use it).
    pub fn kind(&self) -> &'static str {
        match self {
            Self::MeshRenderer { .. } => "MeshRenderer",
            Self::SkinnedMesh { .. } => "SkinnedMesh",
            Self::InstancedMesh { .. } => "InstancedMesh",
            Self::Light(_) => "Light",
            Self::Camera(_) => "Camera",
            Self::Collider(_) => "Collider",
            Self::RigidBody(_) => "RigidBody",
            Self::OverlapEvents(_) => "OverlapEvents",
            Self::AudioSource { .. } => "AudioSource",
            Self::Animator(_) => "Animator",
            Self::Terrain(_) => "Terrain",
            Self::Script(_) => "Script",
            Self::NavVolume(_) => "NavVolume",
            Self::NavArea(_) => "NavArea",
            Self::NavAgent(_) => "NavAgent",
            Self::CullBounds(_) => "CullBounds",
            Self::Ui(_) => "Ui",
            Self::Particles(_) => "Particles",
            Self::Environment(_) => "Environment",
            Self::MaterialParams(_) => "MaterialParams",
            Self::Billboard(_) => "Billboard",
            Self::Text3d(_) => "Text3d",
            Self::Decal(_) => "Decal",
            Self::FogVolume(_) => "FogVolume",
            Self::ParticleSystem(_) => "ParticleSystem",
            Self::Timer(_) => "Timer",
            Self::PauseMode(_) => "PauseMode",
            Self::MaterialOverlay { .. } => "MaterialOverlay",
            Self::BoneAttachment(_) => "BoneAttachment",
            Self::SignalLinks(_) => "SignalLinks",
            Self::Meta(_) => "Meta",
            Self::Unknown { .. } => "Unknown",
        }
    }
}

/// A reusable node tree. A variant starts from `variant_of` and applies its own changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxPrefab {
    /// Source-stable id.
    pub id: IxId,
    /// Display name (also the file name).
    pub name: String,
    /// Nodes; roots have no parent.
    #[serde(default)]
    pub nodes: Vec<IxNode>,
    /// The prefab this one is a variant of.
    #[serde(default)]
    pub variant_of: Option<IxId>,
    /// Property changes to the base's nodes, applied in order.
    #[serde(default)]
    pub overrides: Vec<IxOverride>,
    /// Components removed from the base's nodes.
    #[serde(default)]
    pub removed_components: Vec<IxComponentRemoval>,
    /// Nodes added under the base's nodes.
    #[serde(default)]
    pub added_nodes: Vec<IxNode>,
}

/// A node that instances a prefab. With one prefab root, the node is that root (it takes the
/// root's components and children); with several, they become its children.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxPrefabInstance {
    /// The prefab.
    pub prefab: IxId,
    /// Property changes to the prefab's nodes (targets are prefab node ids), applied in order.
    #[serde(default)]
    pub overrides: Vec<IxOverride>,
    /// Components removed from the prefab's nodes.
    #[serde(default)]
    pub removed_components: Vec<IxComponentRemoval>,
    /// Nodes added under the prefab's nodes (parents are prefab node ids).
    #[serde(default)]
    pub added_nodes: Vec<IxNode>,
}

/// One property change. Paths: `name`, `active`, `visible`, `tags`, `layer`, `transform`,
/// `transform.translation|rotation|scale`, `components[<index>]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxOverride {
    /// The node, by its id in the prefab.
    pub target: IxId,
    /// Which property.
    pub property_path: String,
    /// The new value, as the property's JSON.
    pub value: serde_json::Value,
}

/// A component removed from a prefab node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxComponentRemoval {
    /// The node, by its id in the prefab.
    pub target: IxId,
    /// The component's index in the node's source list.
    pub index: u32,
}
