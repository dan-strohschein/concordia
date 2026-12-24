//! `asset.uv_stats` through the Engine API (M15 15.4b): registered, read-only, refusing bad assets
//! as invalid params, and reading part materials from the model's own prefab. A scripted importer
//! writes the models; the metrics on real glTF models are tested in `concordia-import-gltf`.

mod common;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, MethodInfo};
use concordia_assets::{
    Artifact, AssetError, AssetKind, AssetRef, AssetUvStats, AssetsModule, ImportInput,
    ImportOutput, Importer, Material, MeshData, MeshRenderer, MeshUvs, Slab, TextureUv, UvSet,
    UvWarning, encode,
};
use concordia_core::id::{AssetId, EntityId, PrefabId, name_based};
use concordia_reflect::{DynReflect, Reflect};
use concordia_scene::{EntityDoc, FORMAT_VERSION, PrefabDoc, write_prefab};
use serde_json::{Value, json};

/// An asset id no project has.
const OTHER: &str = "018bcfe5-6800-7fff-bfff-ffffffffffff";

/// Writes the model its source text names: `model` (a prefab drawing parts with several
/// materials), `loose` (mesh sub-assets and no main artifact), `mesh_main` (a mesh as the main
/// artifact) or `nan` (a part whose uv0 has a NaN).
struct Scripted;

impl Importer for Scripted {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        "scripted-model"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["scripted"]
    }
    fn default_settings(&self) -> Value {
        json!({})
    }
    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let asset = input.sub_ids.parent();
        let mut out = ImportOutput::default();
        let mut add = |sub: &str, kind: AssetKind, bytes: Vec<u8>| {
            input.sub_ids.id(sub);
            out.artifacts
                .insert(sub.to_owned(), Artifact { kind, bytes });
        };
        let mesh = |m: &MeshData| encode(m).unwrap();
        match std::str::from_utf8(input.bytes).unwrap().trim() {
            "model" => {
                add("mesh/A/0", AssetKind::Mesh, mesh(&quad()));
                add("mesh/B/0", AssetKind::Mesh, mesh(&quad()));
                for (name, slots) in materials() {
                    add(
                        &format!("material/{name}"),
                        AssetKind::Material,
                        encode(&material(&slots)).unwrap(),
                    );
                }
                let prefab = prefab(asset)?;
                add("", AssetKind::Prefab, prefab.into_bytes());
            }
            "loose" => add("mesh/A/0", AssetKind::Mesh, mesh(&quad())),
            "mesh_main" => {
                add("", AssetKind::Mesh, mesh(&quad()));
                add("mesh/A/0", AssetKind::Mesh, mesh(&quad()));
            }
            "nan" => {
                let mut bad = quad();
                bad.uv0[1] = [f32::NAN, 0.0];
                add("mesh/A/0", AssetKind::Mesh, mesh(&bad));
            }
            other => panic!("unknown script {other}"),
        }
        Ok(out)
    }
}

/// A unit quad with uv0 = xy and no uv1.
fn quad() -> MeshData {
    let positions = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    MeshData {
        uv0: positions.iter().map(|p: &[f32; 3]| [p[0], p[1]]).collect(),
        normals: vec![[0.0, 0.0, 1.0]; 4],
        tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
        aabb: MeshData::compute_aabb(&positions),
        positions,
        indices: vec![0, 1, 2, 0, 2, 3],
        ..MeshData::default()
    }
}

/// The model's materials: the textured slots each reads, with their set.
fn materials() -> [(&'static str, Vec<(&'static str, UvSet)>); 3] {
    [
        (
            "two_slots",
            vec![("base_color", UvSet::Uv1), ("normal", UvSet::Uv1)],
        ),
        ("one_slot", vec![("occlusion", UvSet::Uv1)]),
        ("reads_uv0", vec![("base_color", UvSet::Uv0)]),
    ]
}

/// One slab with a texture in each named slot, read with the given set.
fn material(slots: &[(&str, UvSet)]) -> Material {
    let texture = || Some("builtin:texture/white".parse::<AssetRef>().unwrap());
    let mut slab = Slab::default();
    for (slot, set) in slots {
        let uv = TextureUv {
            set: *set,
            ..TextureUv::default()
        };
        match *slot {
            "base_color" => (slab.base_color_texture, slab.base_color_uv) = (texture(), uv),
            "normal" => (slab.normal_texture, slab.normal_uv) = (texture(), uv),
            "occlusion" => (slab.occlusion_texture, slab.occlusion_uv) = (texture(), uv),
            other => panic!("unknown slot {other}"),
        }
    }
    Material::from_slab(slab)
}

/// Renderers: part A with `two_slots` twice, `one_slot` and `reads_uv0`; another asset's
/// `mesh/B/0` with `one_slot`; this asset's B with `reads_uv0` only.
fn prefab(asset: AssetId) -> Result<String, AssetError> {
    let here = |sub: &str| format!("asset:{asset}#{sub}");
    let draws = [
        (here("mesh/A/0"), "two_slots"),
        (here("mesh/A/0"), "two_slots"),
        (here("mesh/A/0"), "one_slot"),
        (here("mesh/A/0"), "reads_uv0"),
        (format!("asset:{OTHER}#mesh/B/0"), "one_slot"),
        (here("mesh/B/0"), "reads_uv0"),
    ];
    let id = |key: String| -> EntityId { name_based(asset.as_uuid(), key.as_bytes()).unwrap() };
    let mut entities: Vec<EntityDoc> = draws
        .iter()
        .enumerate()
        .map(|(i, (mesh, material))| {
            let renderer = MeshRenderer {
                mesh: mesh.parse().unwrap(),
                material: here(&format!("material/{material}")).parse().unwrap(),
                cast_shadows: true,
                ..MeshRenderer::default()
            };
            let component: Box<dyn DynReflect> = Box::new(renderer);
            EntityDoc::new(
                id(format!("entity/{i}")),
                BTreeMap::from([(MeshRenderer::type_info().name.to_owned(), component)]),
            )
        })
        .collect();
    entities.sort_by_key(|e| e.id);
    let doc = PrefabDoc {
        format: FORMAT_VERSION,
        id: name_based::<PrefabId>(asset.as_uuid(), b"prefab").unwrap(),
        name: "scripted".to_owned(),
        root: id("entity/0".to_owned()),
        entities,
    };
    write_prefab(&doc).map_err(|e| AssetError::Decode(e.to_string()))
}

/// An engine over a project with one scripted file per script name.
struct Fixture {
    engine: Engine,
    session: concordia_core::id::SessionId,
    _dir: tempfile::TempDir,
}

impl Fixture {
    fn new(scripts: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for script in scripts {
            std::fs::write(dir.path().join(format!("{script}.scripted")), script).unwrap();
        }
        let mut config = EngineConfig::new(dir.path());
        config.threads = NonZeroUsize::MIN;
        config.modules = vec![Arc::new(
            AssetsModule::new(dir.path()).with_importer(Arc::new(Scripted)),
        )];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        Self {
            engine,
            session,
            _dir: dir,
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    /// Imports `<script>.scripted` and returns its id.
    fn import(&mut self, script: &str) -> AssetId {
        let report = self
            .call(
                "asset.import",
                json!({"path": format!("{script}.scripted"), "actor": "agent:modeler#1"}),
            )
            .unwrap();
        report["id"].as_str().unwrap().parse().unwrap()
    }

    fn uv_stats(&mut self, id: AssetId) -> Result<Vec<MeshUvs>, concordia_api::ApiError> {
        let result = self.call("asset.uv_stats", json!({"asset": format!("asset:{id}")}))?;
        Ok(serde_json::from_value(result["meshes"].clone()).unwrap())
    }
}

fn part<'a>(stats: &'a [MeshUvs], sub: &str) -> &'a MeshUvs {
    stats
        .iter()
        .find(|s| s.sub_asset == sub)
        .unwrap_or_else(|| panic!("no {sub} in {stats:?}"))
}

#[test]
fn uv1_warnings_are_one_per_material_in_reference_order() {
    let mut fx = Fixture::new(&["model"]);
    let id = fx.import("model");
    let stats = fx.uv_stats(id).unwrap();
    let a = part(&stats, "mesh/A/0");
    let warned: Vec<(&str, UvSet)> = a
        .warnings
        .iter()
        .map(|w| (w.code.as_str(), w.set))
        .collect();
    assert_eq!(
        warned,
        [(UvWarning::UV1_MISSING_BUT_READ, UvSet::Uv1); 2],
        "two_slots is drawn twice but warned once; reads_uv0 isn't warned"
    );
    let one = &a.warnings[0].message;
    let two = &a.warnings[1].message;
    assert!(
        one.starts_with(&format!(
            "asset:{id}#material/one_slot reads uv1 in surface.occlusion_uv,"
        )),
        "{one}"
    );
    assert!(
        two.starts_with(&format!(
            "asset:{id}#material/two_slots reads uv1 in surface.base_color_uv, surface.normal_uv,"
        )),
        "every slot, in slot order: {two}"
    );
}

#[test]
fn a_renderer_of_another_assets_mesh_is_ignored() {
    let mut fx = Fixture::new(&["model"]);
    let id = fx.import("model");
    let stats = fx.uv_stats(id).unwrap();
    assert!(
        part(&stats, "mesh/B/0").warnings.is_empty(),
        "only this asset's renderers name B's materials"
    );
}

#[test]
fn assets_without_a_prefab_have_no_material_warnings() {
    let mut fx = Fixture::new(&["loose", "mesh_main"]);
    for script in ["loose", "mesh_main"] {
        let id = fx.import(script);
        let stats = fx
            .uv_stats(id)
            .unwrap_or_else(|e| panic!("{script}: {e:?}"));
        let a = part(&stats, "mesh/A/0");
        assert!(a.warnings.is_empty(), "{script}: {:?}", a.warnings);
        assert_eq!((a.vertices, a.triangles), (4, 2), "{script}");
    }
}

#[test]
fn a_mesh_measure_refuses_is_an_internal_error_naming_the_part() {
    let mut fx = Fixture::new(&["nan"]);
    let id = fx.import("nan");
    let err = fx.uv_stats(id).unwrap_err();
    assert_eq!(
        err.code(),
        -32603,
        "stored data, not the caller's params: {err:?}"
    );
    for needle in ["mesh/A/0", "uv0", "uvs[1]"] {
        assert!(err.message.contains(needle), "{needle} in {}", err.message);
    }
}

#[test]
fn uv_stats_is_read_only() {
    assert!(!MethodInfo::of::<AssetUvStats>().mutates);
    let mut fx = Fixture::new(&["model"]);
    let id = fx.import("model");
    fx.call(
        "scene.new",
        json!({"path": "scenes/a.scene.ron", "name": "A", "actor": "agent:t"}),
    )
    .unwrap();
    let history = fx.call("txn.history", json!({})).unwrap();
    fx.uv_stats(id).expect("no actor needed");
    assert_eq!(
        fx.call("txn.history", json!({})).unwrap(),
        history,
        "not journaled"
    );
    let undo = fx
        .call("txn.undo", json!({"actor": "agent:t"}))
        .unwrap_err();
    assert_eq!(undo.kind.name(), "NothingToUndo", "{undo:?}");
}

#[test]
fn uv_stats_unknown_asset_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    common::write_png(&dir.path().join("tex/crate.png"), 8, 0);
    let mut config = EngineConfig::new(dir.path());
    config.threads = NonZeroUsize::MIN;
    config.modules = vec![Arc::new(AssetsModule::new(dir.path()))];
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();
    let texture = engine
        .call(
            s,
            "asset.import",
            json!({"path": "tex/crate.png", "actor": "agent:modeler#1"}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for asset in [
        "asset:018bcfe5-6800-7fff-bfff-ffffffffffff".to_owned(),
        "not a reference".to_owned(),
        "builtin:mesh/cube".to_owned(),
        format!("asset:{texture}#mesh/Nope/0"),
    ] {
        let err = engine
            .call(s, "asset.uv_stats", json!({ "asset": asset }))
            .unwrap_err();
        assert_eq!(err.code(), -32602, "{asset}: {err:?}");
    }
    let empty = engine
        .call(
            s,
            "asset.uv_stats",
            json!({ "asset": format!("asset:{texture}") }),
        )
        .unwrap();
    assert_eq!(empty, json!({"meshes": []}), "a texture has no meshes");
    let err = engine
        .call(
            s,
            "asset.uv_stats",
            json!({"asset": format!("asset:{texture}"), "extra": 1}),
        )
        .unwrap_err();
    assert_eq!(err.code(), -32602, "unknown params are refused: {err:?}");
}
