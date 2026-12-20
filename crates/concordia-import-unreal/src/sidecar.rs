//! The bundle's JSON files as typed values (their shapes are `ixbundle-v1.schema.json`'s; each is
//! validated against it before it is read here).

use std::collections::BTreeMap;

use concordia_interchange::{IxCoordSys, IxTextureFilter};
use serde::Deserialize;
use serde_json::{Map, Value};

/// `bundle.json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Manifest {
    /// `major.minor` of the bundle layout.
    pub bundle_version: String,
    /// Unreal space.
    pub coordinate_system: IxCoordSys,
    /// `/Engine` and `/Script` objects the content references (never exported).
    #[serde(default)]
    pub engine_refs: Vec<String>,
    /// The editor version, e.g. "5.4".
    pub engine_version: String,
    /// Every file, with its hash.
    pub files: Vec<ManifestFile>,
    /// glTF coordinates of an Unreal vector: rows of the 3×3 matrix.
    pub glb_from_unreal: [[f64; 3]; 3],
    /// The levels.
    pub levels: Vec<ManifestLevel>,
    /// The Unreal project's name.
    pub project: String,
    /// Content referenced but not written, with why.
    #[serde(default)]
    pub skipped: Vec<Skipped>,
    /// Exported assets' metadata tags (since 1.1; licence evidence).
    #[serde(default)]
    pub asset_tags: Vec<AssetTags>,
}

/// One asset's metadata tags, as the editor holds them.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AssetTags {
    /// The asset.
    pub object_path: String,
    /// Tag names and values.
    pub tags: BTreeMap<String, String>,
}

/// One file of the bundle.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ManifestFile {
    /// What it holds.
    pub kind: String,
    /// Bundle-relative path.
    pub path: String,
    /// Lowercase hex SHA-256 of its bytes.
    pub sha256: String,
    /// Its size in bytes.
    pub size: u64,
    /// The Unreal object it came from.
    pub source: String,
}

/// One level.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ManifestLevel {
    /// Bundle-relative level document.
    pub file: String,
    /// Display name.
    pub name: String,
    /// The level's object path.
    pub object_path: String,
}

/// Content the exporter did not write.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Skipped {
    /// The object.
    pub object_path: String,
    /// Why.
    pub reason: String,
}

/// A link from an expression input (or a root input) to an expression's output.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ExpressionLink {
    /// The expression id.
    pub expression: String,
    /// Its output index.
    pub output: usize,
}

/// One material expression.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Expression {
    /// `MaterialExpression*`.
    pub class: String,
    /// Unique in its graph.
    pub id: String,
    /// Connected inputs by name.
    #[serde(default)]
    pub inputs: BTreeMap<String, ExpressionLink>,
    /// Output names, in order.
    #[serde(default)]
    pub outputs: Vec<String>,
    /// Properties the module dumped.
    #[serde(default)]
    pub properties: Map<String, Value>,
}

/// A material's expression graph.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MaterialGraph {
    /// The expressions.
    pub expressions: Vec<Expression>,
    /// The material's root inputs (`BaseColor`, `Roughness`, ...).
    #[serde(default)]
    pub root: BTreeMap<String, ExpressionLink>,
}

/// Parameter values: a material's defaults or an instance's values.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct Parameters {
    /// Scalars.
    #[serde(default)]
    pub scalars: BTreeMap<String, f64>,
    /// Static switches.
    #[serde(default)]
    pub static_switches: BTreeMap<String, bool>,
    /// Textures (references).
    #[serde(default)]
    pub textures: BTreeMap<String, String>,
    /// Vectors (linear RGBA).
    #[serde(default)]
    pub vectors: BTreeMap<String, [f64; 4]>,
}

/// `materials/*.json`: a material or a material instance.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MaterialFile {
    /// `material` or `material_instance`.
    pub kind: String,
    /// The object path.
    pub object_path: String,
    /// A material's graph (none for instances).
    #[serde(default)]
    pub graph: Option<MaterialGraph>,
    /// Parameter values.
    #[serde(default)]
    pub parameters: Parameters,
    /// An instance's parent.
    #[serde(default)]
    pub parent: Option<String>,
    /// Blend mode, shading model, two-sided and the like.
    #[serde(default)]
    pub properties: Map<String, Value>,
}

/// A box of a body setup (full sizes).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BodyBox {
    /// Centre.
    pub center: [f64; 3],
    /// Rotation quaternion.
    pub rotation: [f64; 4],
    /// Size along X.
    pub x: f64,
    /// Size along Y.
    pub y: f64,
    /// Size along Z.
    pub z: f64,
}

/// A sphere of a body setup.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BodySphere {
    /// Centre.
    pub center: [f64; 3],
    /// Radius.
    pub radius: f64,
}

/// A capsule ("sphyl") of a body setup, along its local Z.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BodySphyl {
    /// Centre.
    pub center: [f64; 3],
    /// Length of the cylinder part.
    pub length: f64,
    /// Radius.
    pub radius: f64,
    /// Rotation quaternion.
    pub rotation: [f64; 4],
}

/// A static mesh's simple collision.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BodySetup {
    /// Boxes.
    #[serde(default)]
    pub boxes: Vec<BodyBox>,
    /// `CTF_USE_DEFAULT`, `CTF_USE_SIMPLE_AS_COMPLEX` or `CTF_USE_COMPLEX_AS_SIMPLE`.
    pub collision_trace_flag: String,
    /// Convex elements, as dumped.
    #[serde(default)]
    pub convex: Vec<Value>,
    /// The body's physical material.
    #[serde(default)]
    pub phys_material: Option<String>,
    /// Spheres.
    #[serde(default)]
    pub spheres: Vec<BodySphere>,
    /// Capsules.
    #[serde(default)]
    pub sphyls: Vec<BodySphyl>,
}

/// `meshes/*.mesh.json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MeshInfo {
    /// The mesh's object path.
    pub object_path: String,
    /// Its GLB, bundle-relative.
    pub glb: String,
    /// Its collision.
    pub body_setup: BodySetup,
}

/// `textures/*.texture.json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TextureInfo {
    /// The texture's object path.
    pub object_path: String,
    /// Its image, bundle-relative.
    pub image: String,
    /// sRGB, compression settings and the like.
    #[serde(default)]
    pub properties: Map<String, Value>,
}

impl TextureInfo {
    /// Whether Unreal treats it as a (DirectX) normal map.
    pub fn is_normal_map(&self) -> bool {
        self.properties
            .get("compression_settings")
            .and_then(Value::as_str)
            == Some("TC_NORMALMAP")
    }

    /// Its `Filter` (M21 21.81): `TF_Nearest` reads the nearest texel, `TF_Bilinear` and
    /// `TF_Trilinear` filter, anything else (`TF_Default`, absent) is the engine's default.
    pub fn filter(&self) -> IxTextureFilter {
        match self.properties.get("filter").and_then(Value::as_str) {
            Some("TF_Nearest") => IxTextureFilter::Nearest,
            Some("TF_Bilinear" | "TF_Trilinear") => IxTextureFilter::Linear,
            _ => IxTextureFilter::Default,
        }
    }
}

/// `physics/*.json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PhysicalMaterialFile {
    /// The object path.
    pub object_path: String,
    /// Friction, restitution, combine modes.
    #[serde(default)]
    pub properties: Map<String, Value>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M21 21.81: a texture's `Filter` reads as the slot's filter.
    #[test]
    fn a_textures_filter_reads_as_its_slots_filter() {
        let info = |filter: Option<&str>| TextureInfo {
            object_path: "/Game/T".into(),
            image: "t.png".into(),
            properties: filter
                .map(|f| {
                    [("filter".to_owned(), Value::from(f))]
                        .into_iter()
                        .collect()
                })
                .unwrap_or_default(),
        };
        assert_eq!(info(Some("TF_Nearest")).filter(), IxTextureFilter::Nearest);
        assert_eq!(info(Some("TF_Trilinear")).filter(), IxTextureFilter::Linear);
        assert_eq!(info(Some("TF_Default")).filter(), IxTextureFilter::Default);
        assert_eq!(info(None).filter(), IxTextureFilter::Default);
    }
}
