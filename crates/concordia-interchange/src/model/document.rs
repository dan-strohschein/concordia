//! The document root: what a format importer or an external exporter hands to the engine.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::anim::{IxAnimController, IxAnimGraph, IxAnimation, IxRig, IxSkeleton};
use super::audio::IxAudioBus;
use super::coords::IxCoordSys;
use super::data::IxDataDoc;
use super::material::{IxMaterial, IxTexture};
use super::physics::IxPhysicsSettings;
use super::project::{IxInputAction, IxInventoryItem, IxUiScaling};
use super::scene::{IxPrefab, IxScene};
use super::script::{IxBehaviorTrace, IxScriptRef};
use super::ui::IxUiTheme;
use crate::id::IxId;
use crate::report::ImportReport;

/// An interchange v1 document: one source project's content in engine-neutral form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxDocument {
    /// `major.minor`, e.g. "1.0" (minor versions are additive; see AGENTS.md).
    pub schema_version: String,
    /// Which engine or tool produced it.
    pub source: IxSource,
    /// The coordinate system every transform and length in the document uses.
    pub coordinate_system: IxCoordSys,
    /// Source files to copy into the project (models, images, audio).
    #[serde(default)]
    pub assets: Vec<IxAsset>,
    /// Images used as textures.
    #[serde(default)]
    pub textures: Vec<IxTexture>,
    /// Materials.
    #[serde(default)]
    pub materials: Vec<IxMaterial>,
    /// Meshes held as data: primitives and vertex arrays (since 1.9).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meshes: Vec<super::mesh::IxMesh>,
    /// Skeletons.
    #[serde(default)]
    pub skeletons: Vec<IxSkeleton>,
    /// Animation clips.
    #[serde(default)]
    pub animations: Vec<IxAnimation>,
    /// Animation state machines (best effort).
    #[serde(default)]
    pub anim_controllers: Vec<IxAnimController>,
    /// Animation graphs in the engine's model, written as `.animgraph.ron` (since 1.4).
    #[serde(default)]
    pub anim_graphs: Vec<IxAnimGraph>,
    /// Procedural rigs in the engine's model, written as `.rig.ron` (since 1.4).
    #[serde(default)]
    pub rigs: Vec<IxRig>,
    /// Reusable node trees (Godot scenes used as instances, Unity prefabs, Blueprint actors).
    #[serde(default)]
    pub prefabs: Vec<IxPrefab>,
    /// Levels.
    #[serde(default)]
    pub scenes: Vec<IxScene>,
    /// Project physics settings.
    #[serde(default)]
    pub physics: IxPhysicsSettings,
    /// Gameplay scripts, each a translation unit.
    #[serde(default)]
    pub scripts: Vec<IxScriptRef>,
    /// Behaviour traces recorded in the source editor (converted by `translate`, M5 5.7).
    #[serde(default)]
    pub traces: Vec<IxBehaviorTrace>,
    /// Input actions and their bindings (since 1.2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input: Vec<IxInputAction>,
    /// How UI canvases scale to the window (since 1.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<IxUiScaling>,
    /// What the source holds, counted by type with how it maps (since 1.2; `import.scan`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inventory: Vec<IxInventoryItem>,
    /// The project's audio buses (since 1.3; empty: the engine's default layout).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_buses: Vec<IxAudioBus>,
    /// UI themes (since 1.3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ui_themes: Vec<IxUiTheme>,
    /// Typed data documents (since 1.3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data: Vec<IxDataDoc>,
    /// Particle systems saved as their own resources, played by path (since 1.36).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<super::effects::IxEffect>,
    /// Textures baked from source resources' settings (since 1.46: noise textures).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub baked_textures: Vec<super::material::IxBakedTexture>,
    /// What the format importer itself could not express (merged into the import report).
    #[serde(default)]
    pub report: ImportReport,
}

/// The engine or tool a document came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxSource {
    /// A Godot 4 project.
    Godot {
        /// Engine version, e.g. "4.7.2".
        engine_version: String,
    },
    /// An Unreal Engine project, through the exporter plugin.
    Unreal {
        /// Engine version, e.g. "5.4".
        engine_version: String,
    },
    /// A Unity project (M17).
    Unity {
        /// Editor version, e.g. "6000.0.23f1".
        editor_version: String,
        /// Render pipeline: "builtin", "urp" or "hdrp".
        pipeline: String,
    },
    /// Anything else (hand-written documents, other tools).
    Other {
        /// The tool's name.
        name: String,
    },
}

/// A source file to copy into the project with an `.import.ron` sidecar (text files: none).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAsset {
    /// Source-stable id.
    pub id: IxId,
    /// Path relative to the source root, `/`-separated (kept under the import's `assets/`).
    pub path: String,
    /// What the file holds.
    pub kind: IxAssetKind,
    /// Models: build level-of-detail clusters for its meshes (none: the engine's default;
    /// since 1.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generate_lods: Option<bool>,
    /// Models: generate `uv1` at import, as `uv1: generate` (none: keep the file's; since 1.8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generate_uv1: Option<bool>,
    /// Models: bake the clips at this many keys a second, from 0 through each clip's end, as
    /// `sample_rate` (0 < rate ≤ 1000; none: the file's keys; since 1.71).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<f64>,
}

/// What an asset file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxAssetKind {
    /// A model (glTF, FBX).
    Model,
    /// An image.
    Image,
    /// A sound.
    Audio,
    /// A font.
    Font,
    /// Anything else, copied as is.
    Other,
    /// A text file the game reads itself (a custom format such as quests or dialogue), copied
    /// as is with no sidecar and registered as a `Text` asset scripts read (since 1.32).
    Text,
}

/// A mesh inside a model asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxMeshRef {
    /// The model asset.
    pub asset: IxId,
    /// The engine sub-asset path, e.g. "mesh/Body" (empty: the asset itself).
    #[serde(default)]
    pub sub_path: String,
}
