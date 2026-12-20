//! Fixture Godot projects written into temporary folders, read through the `godot` format.
#![allow(dead_code)]

use std::path::Path;
use std::sync::Arc;

use concordia_assets::{ChannelPath, Interpolation};
use concordia_gen::glb::{GlbChannel, GlbClip, GlbJoint, GlbModel, GlbSkin, write_glb_model};
use concordia_import_gltf::GltfImporter;
use concordia_import_godot::map::GodotFormat;
use concordia_interchange::{
    ImportPlan, IxComponent, IxDocument, IxFormat, IxNode, IxScene, LowerOptions, ReportEntry,
    lower,
};

/// Where imports go in these tests.
pub const DEST: &str = "imported/godot";

/// A Godot project in a temporary folder.
pub struct Project {
    pub dir: tempfile::TempDir,
}

impl Project {
    /// A project with a `project.godot` and nothing else.
    pub fn new() -> Self {
        let p = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        p.write(
            "project.godot",
            "config_version=5\n\n[application]\n\nconfig/name=\"Fixture\"\nconfig/features=PackedStringArray(\"4.7\")\n",
        );
        p
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    /// Writes `text` at `rel`.
    pub fn write(&self, rel: &str, text: &str) {
        let path = self.dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A static cube model (one node, `mesh`).
    pub fn cube_glb(&self, rel: &str) {
        let bytes = concordia_gen::glb::write_glb(&concordia_assets::shapes::cube([1.0, 2.0, 3.0]))
            .unwrap();
        self.bytes(rel, &bytes);
    }

    /// A skinned model: joints `base` and `tip`, the `mesh` node skinned to them, a clip `wave`.
    pub fn skinned_glb(&self, rel: &str) {
        self.skinned_glb_with(
            rel,
            GlbClip {
                name: "wave".to_owned(),
                channels: vec![GlbChannel {
                    joint: 1,
                    path: ChannelPath::Translation,
                    interpolation: Interpolation::Linear,
                    times: vec![0.0, 1.0],
                    values: vec![0.0, 1.0, 0.0, 0.0, 1.5, 0.0],
                }],
            },
        );
    }

    /// The [`Project::skinned_glb`] model with `clip` instead of `wave`.
    pub fn skinned_glb_with(&self, rel: &str, clip: GlbClip) {
        let skin = GlbSkin::with_rest_inverse_binds(vec![
            GlbJoint::new("base", None, [0.0, 0.5, 0.0]),
            GlbJoint::new("tip", Some(0), [0.0, 1.0, 0.0]),
        ])
        .unwrap();
        let mut mesh = concordia_assets::shapes::cube([0.2, 2.0, 0.2]);
        let n = mesh.positions.len();
        mesh.joints = (0..n).map(|v| [(v % 2) as u16, 0, 0, 0]).collect();
        mesh.weights = vec![[1.0, 0.0, 0.0, 0.0]; n];
        let model = GlbModel {
            mesh: &mesh,
            skin: Some(&skin),
            clips: std::slice::from_ref(&clip),
            base_color: None,
        };
        self.bytes(rel, &write_glb_model(&model).unwrap());
    }

    /// A text glTF whose one mesh `panel` has two parts (two primitives), on node `panel`.
    pub fn two_part_gltf(&self, rel: &str) {
        use base64::Engine as _;
        let tri = |z: f32| [[0.0f32, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z]];
        let bytes: Vec<u8> = [tri(0.0), tri(1.0)]
            .iter()
            .flatten()
            .flatten()
            .flat_map(|c| c.to_le_bytes())
            .collect();
        let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let accessor = |view: u32, z: f32| {
            serde_json::json!({"bufferView": view, "componentType": 5126, "count": 3, "type": "VEC3",
                "min": [0.0, 0.0, z], "max": [1.0, 1.0, z]})
        };
        let gltf = serde_json::json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"name": "panel", "mesh": 0}],
            "meshes": [{"name": "panel", "primitives": [
                {"attributes": {"POSITION": 0}},
                {"attributes": {"POSITION": 1}}
            ]}],
            "accessors": [accessor(0, 0.0), accessor(1, 1.0)],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": 36}
            ],
            "buffers": [{"byteLength": 72, "uri": format!("data:application/octet-stream;base64,{data}")}]
        });
        self.write(rel, &gltf.to_string());
    }

    pub fn bytes(&self, rel: &str, bytes: &[u8]) {
        let path = self.dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    /// The project as an interchange document.
    pub fn read(&self) -> IxDocument {
        format().read(self.path()).unwrap()
    }

    /// The document lowered into `DEST`.
    pub fn lower(&self, doc: &IxDocument) -> ImportPlan {
        lower(doc, &opts(self.path())).unwrap()
    }
}

/// The format with the glTF outline reader.
pub fn format() -> GodotFormat {
    GodotFormat::new(vec![Arc::new(GltfImporter)]).unwrap()
}

pub fn opts(root: &Path) -> LowerOptions {
    LowerOptions::new(DEST, root, "godot").unwrap()
}

/// The scene read from `res://<file>`.
pub fn scene<'d>(doc: &'d IxDocument, file: &str) -> &'d IxScene {
    let id = format!("godot:res://{file}");
    doc.scenes
        .iter()
        .find(|s| s.id.as_str() == id)
        .unwrap_or_else(|| {
            let ids: Vec<&str> = doc.scenes.iter().map(|s| s.id.as_str()).collect();
            panic!("no scene {id}; scenes: {ids:?}")
        })
}

/// The node at `path` in `scene`.
pub fn node<'s>(scene: &'s IxScene, path: &str) -> &'s IxNode {
    scene
        .nodes
        .iter()
        .find(|n| n.id.as_str() == path)
        .unwrap_or_else(|| {
            let ids: Vec<&str> = scene.nodes.iter().map(|n| n.id.as_str()).collect();
            panic!("no node {path}; nodes: {ids:?}")
        })
}

/// The kinds of a node's components.
pub fn kinds(n: &IxNode) -> Vec<&'static str> {
    n.components.iter().map(IxComponent::kind).collect()
}

/// The report entries about `object`.
pub fn entries<'r>(entries: &'r [ReportEntry], object: &str) -> Vec<&'r ReportEntry> {
    entries
        .iter()
        .filter(|e| e.source_ref.object == object)
        .collect()
}

/// The first component of `kind` on `n`.
pub fn component<'n>(n: &'n IxNode, kind: &str) -> &'n IxComponent {
    n.components
        .iter()
        .find(|c| c.kind() == kind)
        .unwrap_or_else(|| panic!("{} has no {kind}: {:?}", n.id, kinds(n)))
}

/// Every component type a lowered scene may hold.
pub fn registry() -> concordia_reflect::TypeRegistry {
    let mut reg = concordia_reflect::TypeRegistry::new();
    concordia_scene::builtin::register(&mut reg).unwrap();
    concordia_render_types::register_components(&mut reg).unwrap();
    concordia_api::EngineModule::register_types(
        &concordia_physics::PhysicsModule::new(Default::default()),
        &mut reg,
    )
    .unwrap();
    concordia_assets::register_types(&mut reg).unwrap();
    reg
}

pub fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}
