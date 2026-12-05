//! M15's gate (automatic UVs; the plan's "Amended gate"). Every item runs the shipped code end to
//! end, through a project and the Engine API (or, for item 4, the MCP server as an agent drives
//! it); none pins the unwrapper's output, which `ALGORITHM_VERSION` bumps may move. `just
//! gate-tests M15` also runs, by name, the unwrapper's determinism and bars tests and 15.2b's
//! byte-identity pins (item 5).
//!
//! 1. `m15_obj_without_uvs`: an OBJ without `vt` imports with a generated `uv0` that meets R4's
//!    bars and is identical at 1, 2 and 8 job threads.
//! 2. `m15_generated_rock_uv1`: `gen.run`'s rock gets a unique `uv1`; its `uv0`, positions and
//!    recorded output hash are the generator's.
//! 3. `m15_uv1_view`: the rock's and the Fox's `uv1` in the `uv1` view (goldens), and L∞ ≤ 2.0.
//! 4. `m15_agent_unwraps_over_mcp`: the modeler unwraps, measures, lays out and undoes over MCP.
//! 5. `m15_defaults_change_nothing`: default imports generate nothing (plus the pins by name).
//! 6. `m15_reimport_is_cached`: an unchanged re-import is cached, and the unwrap is a DDC hit.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use concordia_api::Engine;
use concordia_assets::{
    AssetDb, AssetError, AssetRef, DerivedCache, ImportInput, Importer, MeshData, MeshUvs, Sidecar,
    SubIds, UvGeneration, UvSetStats,
};
use concordia_core::ddc::{Ddc, DdcKey};
use concordia_core::id::{AssetId, SessionId, TypedId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::Vec3;
use concordia_gen::mesh::MeshRequest;
use concordia_import_gltf::GltfImporter;
use concordia_testkit::golden::RgbaImage;
use concordia_tests::scene_build::SceneBuilder;
use concordia_unwrap::corpus::{Corpus, generate_obj};
use concordia_uv_metrics::{MetricSettings, UvMesh, measure, uv_hash};
use serde_json::{Value, json};

use crate::import_gate::assert_goldens;

/// The acting tool.
const ACTOR: &str = "tool:m15-gate";
/// The golden suite.
const SUITE: &str = "m15_uvs";

/// One of R4's bar sets (value ≤ limit, utilisation ≥ floor).
#[derive(Debug, Clone, Copy)]
struct Bars {
    l2: f64,
    linf: f64,
    utilisation: f64,
}

/// R4's bars.
const R4: Bars = Bars {
    l2: 1.10,
    linf: 2.0,
    utilisation: 0.60,
};

/// R4's bars for surface-nets meshes (`gen`'s rocks): L∞ ≤ 3.0.
const R4_SURFACE_NETS: Bars = Bars { linf: 3.0, ..R4 };

/// Asserts a UV set has no flips or overlaps, stays in the unit square and meets `bars`.
fn assert_bars(name: &str, s: &UvSetStats, bars: Bars) {
    assert_eq!((s.flips, s.overlaps), (0, 0), "{name}: {s:?}");
    assert_eq!(s.out_of_unit_square, 0, "{name}: {s:?}");
    assert!(
        s.l2_stretch <= bars.l2,
        "{name}: L2 over {}: {s:?}",
        bars.l2
    );
    assert!(
        s.linf_stretch <= bars.linf,
        "{name}: L∞ over {}: {s:?}",
        bars.linf
    );
    assert!(
        s.utilisation >= bars.utilisation,
        "{name}: utilisation under {}: {s:?}",
        bars.utilisation
    );
}

/// `uvs` of `mesh` measured as `asset.uv_stats` measures it.
fn stats(mesh: &MeshData, uvs: &[[f32; 2]]) -> UvSetStats {
    assert_eq!(uvs.len(), mesh.positions.len(), "a UV per vertex");
    let uv = UvMesh {
        positions: &mesh.positions,
        indices: &mesh.indices,
        uvs,
    };
    UvSetStats::from_metrics(&measure(&uv, &MetricSettings::default()).unwrap())
}

/// A fresh temporary project whose manifest is `manifest`.
fn project(manifest: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), manifest).unwrap();
    dir
}

/// The project at `dir` opened as the gate's tool.
fn builder(dir: &Path) -> SceneBuilder {
    SceneBuilder::open(dir, ACTOR, "m15-gate").unwrap()
}

/// `asset.import`s `path` as the gate's tool; the result.
fn import(b: &mut SceneBuilder, path: &str) -> Value {
    b.call("asset.import", json!({"path": path, "actor": ACTOR}))
        .unwrap()
}

/// The mesh sub-asset refs of an `asset.import` or `gen.run` result (none for an animation-only file).
fn mesh_refs(out: &Value) -> Vec<AssetRef> {
    let id = out["id"].as_str().expect("an asset id");
    let refs: Vec<AssetRef> = out["sub_assets"]
        .as_array()
        .expect("sub-assets")
        .iter()
        .filter_map(Value::as_str)
        .filter(|s| s.starts_with("mesh/"))
        .map(|s| format!("asset:{id}#{s}").parse().unwrap())
        .collect();
    refs
}

/// The imported mesh `reference`.
fn load(engine: &mut Engine, reference: &AssetRef) -> MeshData {
    let db = engine.state_mut::<AssetDb>().expect("the assets module");
    db.load_mesh(reference).unwrap()
}

/// `asset.uv_stats` of the asset `id`.
fn uv_stats(b: &mut SceneBuilder, id: &str) -> Vec<MeshUvs> {
    let out = b
        .call("asset.uv_stats", json!({"asset": format!("asset:{id}")}))
        .unwrap();
    serde_json::from_value(out["meshes"].clone()).unwrap()
}

/// The `.import.ron` of `path` (project-relative) under `root`.
fn sidecar(root: &Path, path: &str) -> Sidecar {
    Sidecar::read(&Sidecar::path_for(&root.join(path))).unwrap()
}

/// Sets `settings` keys in the sidecar of `path` (project-relative) under `root`.
fn set_settings(root: &Path, path: &str, settings: Value) {
    let file = Sidecar::path_for(&root.join(path));
    let mut s = Sidecar::read(&file).unwrap();
    for (key, value) in settings.as_object().expect("an object") {
        s.settings[key] = value.clone();
    }
    s.write(&file).unwrap();
}

/// `Models/<rel>` of the fetched Khronos samples (`just gltf-assets`).
fn sample(rel: &str) -> PathBuf {
    let path = Corpus::workspace().sample_path(rel);
    assert!(path.is_file(), "{}: run `just gltf-assets`", path.display());
    path
}

/// Copies sample file `rel` into the project at `root` under `to`.
fn copy_sample(root: &Path, rel: &str, to: &str) {
    let dst = root.join(to);
    std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
    std::fs::copy(sample(rel), dst).unwrap();
}

// Item 1 ------------------------------------------------------------------------------------------

/// The corpus rock as an OBJ without `vt`, imported in a fresh project on `threads` job threads;
/// its notes and its one mesh.
fn import_obj_rock(threads: usize) -> (Value, MeshData) {
    let dir = project("[assets]\n");
    let obj = generate_obj("obj_rock").unwrap();
    assert!(!obj.contains("\nvt "), "the OBJ has no UVs");
    std::fs::write(dir.path().join("rock.obj"), obj).unwrap();
    let loaded = concordia_app::Project::load(dir.path()).unwrap();
    let mut config = loaded.engine_config().unwrap();
    config.threads = NonZeroUsize::new(threads).unwrap();
    let mut engine = Engine::new(config).unwrap();
    let session: SessionId = engine.open_session();
    let out = engine
        .call(
            session,
            "asset.import",
            json!({"path": "rock.obj", "actor": ACTOR}),
        )
        .unwrap();
    let refs = mesh_refs(&out);
    assert_eq!(refs.len(), 1, "one mesh part: {out}");
    let mesh = load(&mut engine, &refs[0]);
    (out["notes"].clone(), mesh)
}

/// Item 1: an OBJ without UVs imports through the project with a generated `uv0` that meets the
/// bars, bit-identical at 1, 2 and 8 threads (compared with each other, not a pinned hash).
#[test]
fn m15_obj_without_uvs() {
    let (notes, mesh) = import_obj_rock(1);
    assert!(
        notes.to_string().contains(": uv0 generated ("),
        "the report says uv0 was generated: {notes}"
    );
    assert!(mesh.uv1.is_empty(), "uv1 is left alone");
    assert_bars("obj_rock uv0", &stats(&mesh, &mesh.uv0), R4);
    let hash = uv_hash(&mesh.uv0, &mesh.indices);
    for threads in [2, 8] {
        let (_, other) = import_obj_rock(threads);
        assert_eq!(
            uv_hash(&other.uv0, &other.indices),
            hash,
            "uv0 at {threads} threads is the 1-thread unwrap"
        );
        assert_eq!(other, mesh, "the whole mesh at {threads} threads");
    }
}

// Item 2 ------------------------------------------------------------------------------------------

/// A small rock (the one `generators_use_no_platform_maths` pins) and its seed.
fn rock() -> (MeshRequest, u64) {
    let request = MeshRequest::Rock {
        size: [2.0, 1.5, 1.8],
        detail: 36,
        roughness: 0.25,
        strata: 0.3,
        lumps: 5,
    };
    (request, 77)
}

/// Where the gate generates its rock.
const ROCK: &str = "assets/rocks/rock.glb";

/// `gen.run`s the rock into the project; its mesh ref.
fn generate_rock(b: &mut SceneBuilder) -> String {
    let (request, seed) = rock();
    b.generate(ROCK, serde_json::to_value(&request).unwrap(), seed)
        .unwrap()
}

/// Every corner's position and `uv0` bits, sorted (independent of the seam split's order).
fn corners(m: &MeshData) -> Vec<([u32; 3], [u32; 2])> {
    let mut c: Vec<_> = m
        .indices
        .iter()
        .map(|&i| {
            let (p, uv) = (m.positions[i as usize], m.uv0[i as usize]);
            (p.map(f32::to_bits), uv.map(f32::to_bits))
        })
        .collect();
    c.sort_unstable();
    c
}

/// Item 2: `gen.run` makes a rock whose part has a unique `uv1`; its `uv0`, positions and
/// recorded output hash are exactly the generator's.
#[test]
fn m15_generated_rock_uv1() {
    let dir = project("[assets]\n\n[gen]\n");
    let mut b = builder(dir.path());
    let reference: AssetRef = generate_rock(&mut b).parse().unwrap();
    let mesh = load(b.engine_mut(), &reference);
    assert_bars("rock uv1", &stats(&mesh, &mesh.uv1), R4_SURFACE_NETS);

    let (request, seed) = rock();
    let built = concordia_gen::mesh::build(&request, seed).unwrap();
    assert_eq!(mesh.indices.len(), built.indices.len(), "triangles kept");
    assert_eq!(corners(&mesh), corners(&built), "uv0 and positions kept");
    let glb = concordia_gen::glb::write_glb(&built).unwrap();
    assert_eq!(
        std::fs::read(dir.path().join(ROCK)).unwrap(),
        glb,
        "the file is the generator's GLB"
    );
    let provenance = sidecar(dir.path(), ROCK).provenance.expect("provenance");
    assert_eq!(
        provenance.output,
        Some(concordia_gen::restore::output_hash(&glb)),
        "the recorded output hash is the generator's"
    );
}

// Item 3 ------------------------------------------------------------------------------------------

/// Where the gate puts the Fox.
const FOX: &str = "assets/models/fox/Fox.glb";
/// The `uv1` view's capture size.
const SHOT: (u32, u32) = (640, 480);

/// Imports the Fox with `uv1: generate` (its sidecar edited, then re-imported); the result.
fn import_fox_with_uv1(b: &mut SceneBuilder) -> Value {
    copy_sample(b.root(), "Fox/glTF-Binary/Fox.glb", FOX);
    import(b, FOX);
    set_settings(b.root(), FOX, json!({"uv1": "generate"}));
    let out = import(b, FOX);
    assert_eq!(out["cached"], false, "the new setting re-imports: {out}");
    out
}

/// A view of the box `aabb` from its front-right, above, framing it whole.
fn framing(aabb: ([f32; 3], [f32; 3])) -> Value {
    let (lo, hi) = (Vec3::from(aabb.0), Vec3::from(aabb.1));
    let centre = (lo + hi) * 0.5;
    let radius = (hi - lo).length() * 0.5;
    let eye = centre + Vec3::new(0.9, 0.6, 1.2).normalize() * radius * 2.6;
    let view = concordia_render::View {
        eye,
        target: centre,
        projection: concordia_render::Projection::default(),
    };
    serde_json::to_value(view).unwrap()
}

/// `meshes` alone in a fresh scene, in the `uv1` view framed on their bounds; None without a GPU
/// (allowed unless `CONCORDIA_REQUIRE_GPU=1`).
fn uv1_view(b: &mut SceneBuilder, name: &str, meshes: &[AssetRef]) -> Option<RgbaImage> {
    b.fresh(&format!("scenes/{name}.scene.ron"), name).unwrap();
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for (i, mesh) in meshes.iter().enumerate() {
        let aabb = load(b.engine_mut(), mesh).aabb;
        for k in 0..3 {
            lo[k] = lo[k].min(aabb.0[k]);
            hi[k] = hi[k].max(aabb.1[k]);
        }
        b.call(
            "entity.spawn",
            json!({"components": {
                "Name": format!("{name} {i}"),
                "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                "MeshRenderer": {"mesh": mesh.to_string(), "material": "builtin:material/default"},
            }, "actor": ACTOR}),
        )
        .unwrap();
    }
    let params = json!({"view": framing((lo, hi)), "width": SHOT.0, "height": SHOT.1,
                        "view_mode": "uv1"});
    let shot = b.screenshot(params);
    b.save().unwrap();
    match shot {
        Ok(image) => Some(image),
        Err(e) if e.to_string().contains("GpuUnavailable") => {
            assert!(
                !concordia_testkit::gpu_required(),
                "capture failed on a required GPU: {e}"
            );
            None
        }
        Err(e) => panic!("capture.screenshot: {e}"),
    }
}

/// Asserts every part of `meshes` has a generated `uv1` with L∞ ≤ 2.0 (with R4's other bars).
fn assert_uv1_undistorted(name: &str, meshes: &[MeshUvs]) {
    assert!(!meshes.is_empty(), "{name} has meshes");
    for part in meshes {
        let uv1 = part.uv1.as_ref().unwrap_or_else(|| panic!("{name}: uv1"));
        assert_eq!(
            uv1.generated,
            Some(UvGeneration::Filled),
            "{name}: {part:?}"
        );
        assert_bars(&format!("{name} {}", part.sub_asset), uv1, R4);
    }
}

/// Item 3: the generated rock and the Fox (`uv1: generate`) in the `uv1` view, as goldens, and
/// numerically: L∞ ≤ 2.0 on both, since a golden alone can't prove "no visible distortion".
#[test]
fn m15_uv1_view() {
    let dir = project("[assets]\n\n[gen]\n\n[render]\n");
    let mut b = builder(dir.path());
    let rock: AssetRef = generate_rock(&mut b).parse().unwrap();
    let fox = import_fox_with_uv1(&mut b);
    let rock_id = match &rock {
        AssetRef::Asset { id, .. } => id.to_string(),
        other => panic!("an asset ref: {other}"),
    };
    let fox_id = fox["id"].as_str().unwrap().to_owned();
    assert_uv1_undistorted("rock", &uv_stats(&mut b, &rock_id));
    assert_uv1_undistorted("fox", &uv_stats(&mut b, &fox_id));

    let mut images = Vec::new();
    for (name, meshes) in [("rock_uv1", vec![rock]), ("fox_uv1", mesh_refs(&fox))] {
        let Some(image) = uv1_view(&mut b, name, &meshes) else {
            return;
        };
        images.push((name, image));
    }
    assert_goldens(SUITE, &images);
}

// Item 4 ------------------------------------------------------------------------------------------

/// Item 4: over MCP, as Claude Code drives it (the Studio hook stamps each call), the modeler
/// unwraps a model with `asset_unwrap`, reads `asset_uv_stats` (a filled `uv1` meeting the bars),
/// lays it out with `asset_uv_layout` (a PNG whose legend has one entry per chart) and undoes the
/// unwrap with `txn_undo`, which restores the sidecar's bytes and the mesh.
#[tokio::test(flavor = "multi_thread")]
async fn m15_agent_unwraps_over_mcp() {
    use concordia_tests::studio_gate::{agent_call, mcp, new_project};
    const MODELER: Option<&str> = Some("modeler");
    const BOX: &str = "assets/models/box/Box.glb";
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path());
    copy_sample(&root, "Box/glTF-Binary/Box.glb", BOX);
    let server = mcp(&root).await;
    let open = json!({"path": "scenes/main.scene.ron"});
    agent_call(&root, &server, Some("level-designer"), "scene_open", open).await;
    let imported = agent_call(
        &root,
        &server,
        MODELER,
        "asset_import",
        json!({"path": BOX}),
    )
    .await;
    let asset = format!("asset:{}", imported["id"].as_str().unwrap());
    let sidecar_file = Sidecar::path_for(&root.join(BOX));
    let sidecar_before = std::fs::read(&sidecar_file).unwrap();
    let mesh_before = mesh_hash(&root, BOX);
    let stats_before = agent_call(
        &root,
        &server,
        MODELER,
        "asset_uv_stats",
        json!({"asset": asset}),
    )
    .await;
    assert!(
        stats_before["meshes"][0]["uv1"].is_null(),
        "no uv1 yet: {stats_before}"
    );

    let unwrap = json!({"asset": asset, "uv1": "generate"});
    let unwrapped = agent_call(&root, &server, MODELER, "asset_unwrap", unwrap).await;
    assert_eq!(unwrapped["written"], true, "{unwrapped}");
    assert_ne!(std::fs::read(&sidecar_file).unwrap(), sidecar_before);
    let stats = agent_call(
        &root,
        &server,
        MODELER,
        "asset_uv_stats",
        json!({"asset": asset}),
    )
    .await;
    let meshes: Vec<MeshUvs> = serde_json::from_value(stats["meshes"].clone()).unwrap();
    assert_uv1_undistorted("box", &meshes);
    assert_ne!(mesh_hash(&root, BOX), mesh_before, "the mesh gained a uv1");

    for part in &meshes {
        let layout = json!({"asset": asset, "part": part.sub_asset, "set": "Uv1"});
        let out = agent_call(&root, &server, MODELER, "asset_uv_layout", layout).await;
        let png = root.join(out["path"].as_str().expect("a path"));
        assert!(png.is_file(), "the layout PNG exists: {}", png.display());
        let legend = out["legend"].as_array().expect("a legend");
        let charts = part.uv1.as_ref().unwrap().charts as usize;
        assert_eq!(legend.len(), charts, "a legend entry per chart: {out}");
    }

    agent_call(&root, &server, MODELER, "txn_undo", json!({})).await;
    assert_eq!(
        std::fs::read(&sidecar_file).unwrap(),
        sidecar_before,
        "undo restores the sidecar's bytes"
    );
    assert_eq!(mesh_hash(&root, BOX), mesh_before, "undo restores the mesh");
    let stats_after = agent_call(
        &root,
        &server,
        MODELER,
        "asset_uv_stats",
        json!({"asset": asset}),
    )
    .await;
    assert_eq!(
        stats_after, stats_before,
        "the engine serves the old mesh again"
    );
    server.shutdown().await;
}

/// BLAKE3 (as `gen`'s output hash) of the mesh artifacts the project at `root` holds for `path` under its sidecar as it
/// is now, read from the DDC the server wrote by a second engine on the project (with the
/// project's setting defaults, so the import key is the server's); the sidecar is left untouched.
fn mesh_hash(root: &Path, path: &str) -> String {
    let sidecar_file = Sidecar::path_for(&root.join(path));
    let text = std::fs::read(&sidecar_file).unwrap();
    let config = concordia_app::Project::load(root)
        .unwrap()
        .engine_config()
        .unwrap();
    let mut engine = Engine::new(config).unwrap();
    let db = engine.state_mut::<AssetDb>().expect("the assets module");
    let report = db.import(Path::new(path)).unwrap();
    assert!(
        report.cached,
        "the server imported {path} under this sidecar"
    );
    let mut bytes = Vec::new();
    for sub in report.sub_assets.keys().filter(|s| s.starts_with("mesh/")) {
        let reference: AssetRef = format!("asset:{}#{sub}", report.id).parse().unwrap();
        let mesh = concordia_assets::encode(&db.load_mesh(&reference).unwrap()).unwrap();
        for part in [sub.as_bytes(), &mesh] {
            bytes.extend_from_slice(&(part.len() as u64).to_le_bytes());
            bytes.extend_from_slice(part);
        }
    }
    assert_eq!(
        std::fs::read(&sidecar_file).unwrap(),
        text,
        "reading the DDC leaves the sidecar alone"
    );
    concordia_gen::restore::output_hash(&bytes)
}

// Item 5 ------------------------------------------------------------------------------------------

/// The hand-made glTF and FBX fixtures (directories copied whole, for their companions).
fn fixture_dirs() -> [PathBuf; 2] {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    [
        root.join("crates/concordia-import-gltf/tests/fixtures"),
        root.join("tests/fixtures/fbx"),
    ]
}

/// The model files among `dir`'s files (`draco_required.gltf` is refused by design).
fn models(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| [".gltf", ".glb", ".fbx"].iter().any(|x| n.ends_with(x)))
        .filter(|n| n != "draco_required.gltf")
        .collect();
    names.sort();
    names
}

/// Item 5 through the project: every glTF and FBX fixture imports under its default sidecar with
/// no UV keys written, no notes, no generated set recorded and none reported by `asset.uv_stats`.
/// Byte identity against the pre-M15 artifacts is pinned by 15.2b's
/// `default_settings_keep_artifacts_byte_identical` (glTF, with every Khronos sample, and FBX),
/// which `just gate-tests M15` runs by name rather than copying the pins here.
#[test]
fn m15_defaults_change_nothing() {
    let dir = project("[assets]\n");
    let mut b = builder(dir.path());
    let mut imported = 0;
    for source in fixture_dirs() {
        for entry in std::fs::read_dir(&source).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), dir.path().join(entry.file_name())).unwrap();
        }
        for name in models(&source) {
            let out = import(&mut b, &name);
            assert!(out.get("notes").is_none(), "{name}: no notes: {out}");
            let settings = sidecar(dir.path(), &name).settings;
            for key in ["uvs", "uv1", "uv_resolution"] {
                assert!(settings.get(key).is_none(), "{name}: {key} in {settings}");
            }
            for reference in mesh_refs(&out) {
                let db = b.engine_mut().state_mut::<AssetDb>().unwrap();
                assert_eq!(db.uv_provenance(&reference).unwrap(), None, "{reference}");
            }
            let id = out["id"].as_str().unwrap().to_owned();
            for part in uv_stats(&mut b, &id) {
                let generated = [Some(&part.uv0), part.uv1.as_ref()]
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.generated);
                assert_eq!(generated.count(), 0, "{name}: {part:?}");
            }
            imported += 1;
        }
    }
    assert!(imported >= 10, "every fixture: {imported}");
}

// Item 6 ------------------------------------------------------------------------------------------

/// The project's DDC, counting what an importer reads and writes through it.
struct Counting {
    ddc: Ddc,
    hits: Mutex<usize>,
    puts: Mutex<usize>,
}

impl DerivedCache for Counting {
    fn get(&self, key: &DdcKey) -> Result<Option<Vec<u8>>, AssetError> {
        let found = DerivedCache::get(&self.ddc, key)?;
        *self.hits.lock().unwrap() += usize::from(found.is_some());
        Ok(found)
    }

    fn put(&self, key: &DdcKey, bytes: &[u8]) -> Result<(), AssetError> {
        *self.puts.lock().unwrap() += 1;
        DerivedCache::put(&self.ddc, key, bytes)
    }
}

/// Every file under `dir`, relative.
fn tree(dir: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => stack.push(path),
                false => {
                    found.insert(path.strip_prefix(dir).unwrap().to_owned());
                }
            }
        }
    }
    found
}

/// Item 6: re-importing a model with `uv1: generate` unchanged reports `cached: true` and writes
/// nothing new to the DDC; an import that does run again (a setting the unwrap doesn't read
/// changed) takes the unwrap from the DDC, with nothing recomputed or written.
#[test]
fn m15_reimport_is_cached() {
    const FOX_FILE: &str = "Fox.glb";
    let dir = project("[assets]\n");
    let mut b = builder(dir.path());
    copy_sample(dir.path(), "Fox/glTF-Binary/Fox.glb", FOX_FILE);
    import(&mut b, FOX_FILE);
    set_settings(dir.path(), FOX_FILE, json!({"uv1": "generate"}));
    let first = import(&mut b, FOX_FILE);
    assert_eq!(first["cached"], false, "{first}");
    let ddc_root = dir.path().join(".concordia/ddc");
    let before = tree(&ddc_root);
    let again = import(&mut b, FOX_FILE);
    assert_eq!(again["cached"], true, "{again}");
    assert_eq!(
        again["notes"], first["notes"],
        "the same notes from the cache"
    );
    assert_eq!(tree(&ddc_root), before, "nothing new in the DDC");

    let mut settings = sidecar(dir.path(), FOX_FILE).settings;
    settings["emissive_reference_ev100"] = json!(9.0);
    let cache = Counting {
        ddc: Ddc::new(ddc_root),
        hits: Mutex::new(0),
        puts: Mutex::new(0),
    };
    let bytes = std::fs::read(dir.path().join(FOX_FILE)).unwrap();
    let parent = AssetId::try_from_uuid(concordia_core::id::Uuid::new_v5(
        &concordia_core::id::Uuid::NAMESPACE_OID,
        b"m15-gate",
    ))
    .unwrap();
    let mut sub_ids = SubIds::new(parent, BTreeMap::new());
    let read = |n: &str| -> Result<Vec<u8>, AssetError> {
        std::fs::read(dir.path().join(n)).map_err(|e| AssetError::Io(e.to_string()))
    };
    let jobs = JobSystem::new(NonZeroUsize::new(2).unwrap()).unwrap();
    let out = GltfImporter
        .import(ImportInput {
            path: Path::new(FOX_FILE),
            bytes: &bytes,
            settings: &settings,
            read_relative: &read,
            sub_ids: &mut sub_ids,
            derived: &cache,
            jobs: &jobs,
            dependencies: &Default::default(),
        })
        .unwrap();
    let parts = out.uv_provenance.len();
    assert!(parts >= 1, "the import generated uv1: {:?}", out.notes);
    assert_eq!(*cache.puts.lock().unwrap(), 0, "nothing recomputed");
    assert_eq!(
        *cache.hits.lock().unwrap(),
        parts,
        "one unwrap hit per part"
    );
}
