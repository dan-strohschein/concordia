//! Generated meshes ask for a unique `uv1` (M15 15.3): `gen.run` writes the same GLB bytes as
//! before, and the import unwraps `Rock`, `Sdf` and `CanyonTile` meshes into a second UV set.

use std::time::Instant;

use concordia_api::{Engine, EngineConfig};
use concordia_app::Project;
use concordia_assets::{AssetDb, AssetRef, MeshData, Sidecar};
use concordia_core::id::SessionId;
use concordia_gen::canyon::{Canyon, TILES};
use concordia_gen::mesh::{MeshRequest, SdfShape};
use concordia_uv_metrics::{MetricSettings, UvMesh, measure};
use serde_json::{Value, json};

const ACTOR: &str = "agent:modeler";

/// M15's R4 bars for a surface-nets mesh.
const L2_BAR: f64 = 1.10;
const LINF_BAR: f64 = 3.0;
const UTILISATION_BAR: f64 = 0.60;

/// The engine on an empty project with `[gen]`, and one session.
struct Rig {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("concordia.toml"), "[assets]\n\n[gen]\n").unwrap();
        let project = Project::load(dir.path()).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.modules = project.modules().unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        Self {
            dir,
            engine,
            session,
        }
    }

    /// `gen.run`s a mesh request; returns the call's result.
    fn generate(&mut self, request: &MeshRequest, seed: u64, path: &str) -> Value {
        let params = json!({"provider": "mesh", "request": request, "seed": seed,
                            "path": path, "actor": ACTOR});
        self.engine
            .call(self.session, "gen.run", params.clone())
            .unwrap_or_else(|e| panic!("gen.run {params}: {e:?}"))
    }

    fn sidecar(&self, path: &str) -> Sidecar {
        Sidecar::read(&Sidecar::path_for(&self.dir.path().join(path))).unwrap()
    }

    /// The imported mesh of a `gen.run` result.
    fn mesh(&mut self, out: &Value) -> MeshData {
        let id = out["id"].as_str().unwrap();
        let mesh = out["sub_assets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .find(|s| s.starts_with("mesh/"))
            .unwrap_or_else(|| panic!("a mesh sub-asset: {out}"))
            .to_owned();
        let reference: AssetRef = format!("asset:{id}#{mesh}").parse().unwrap();
        let db = self.engine.state_mut::<AssetDb>().unwrap();
        db.load_mesh(&reference).unwrap()
    }
}

/// A small rock (the one `generators_use_no_platform_maths` pins).
fn rock() -> MeshRequest {
    MeshRequest::Rock {
        size: [2.0, 1.5, 1.8],
        detail: 36,
        roughness: 0.25,
        strata: 0.3,
        lumps: 5,
    }
}

fn blob() -> MeshRequest {
    MeshRequest::Sdf {
        shapes: vec![
            SdfShape::Sphere {
                center: [0.0, 0.0, 0.0],
                radius: 1.0,
            },
            SdfShape::Box {
                center: [0.8, 0.3, 0.0],
                half: [0.5, 0.4, 0.6],
            },
        ],
        smooth: 0.3,
        cell: 0.05,
    }
}

/// Every triangle corner's position and `uv0` bits, sorted: equal whatever order the import's
/// seam splits and meshlet build leave the vertices and triangles in.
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

/// Asserts `uv1` covers the mesh and meets every R4 bar.
fn assert_unique_uv1(name: &str, m: &MeshData) {
    assert_eq!(m.uv1.len(), m.positions.len(), "{name}: a uv1 per vertex");
    let metrics = measure(
        &UvMesh {
            positions: &m.positions,
            indices: &m.indices,
            uvs: &m.uv1,
        },
        &MetricSettings::default(),
    )
    .unwrap();
    assert_eq!(
        (metrics.flips, metrics.overlaps),
        (0, 0),
        "{name}: {metrics:?}"
    );
    assert_eq!(metrics.out_of_unit_square, 0, "{name}: {metrics:?}");
    assert!(metrics.l2_stretch <= L2_BAR, "{name}: {metrics:?}");
    assert!(metrics.linf_stretch <= LINF_BAR, "{name}: {metrics:?}");
    assert!(
        metrics.utilisation >= UTILISATION_BAR,
        "{name}: {metrics:?}"
    );
}

/// `gen.run` makes a rock whose import carries a unique `uv1` meeting the bars; its sidecar asks
/// for it beside `meshlets: true`, and its `uv0` is the generator's, corner for corner.
#[test]
fn generated_rock_gets_unique_uv1() {
    const PATH: &str = "assets/rocks/rock.glb";
    let mut rig = Rig::new();
    let out = rig.generate(&rock(), 77, PATH);
    let settings = rig.sidecar(PATH).settings;
    assert_eq!(settings["uv1"], json!("generate"), "{settings:?}");
    assert_eq!(settings["meshlets"], json!(true), "{settings:?}");
    let m = rig.mesh(&out);
    assert_unique_uv1("rock", &m);
    let built = concordia_gen::mesh::build(&rock(), 77).unwrap();
    assert_eq!(m.indices.len(), built.indices.len(), "triangles kept");
    assert_eq!(corners(&m), corners(&built), "uv0 and positions unchanged");
}

/// An SDF shape asks for `uv1` too; the sweeps and primitives keep their sidecars as before.
#[test]
fn sdf_meshes_get_uv1_and_other_shapes_do_not() {
    let mut rig = Rig::new();
    let out = rig.generate(&blob(), 0, "assets/blob.glb");
    assert_eq!(
        rig.sidecar("assets/blob.glb").settings["uv1"],
        json!("generate")
    );
    assert_unique_uv1("sdf", &rig.mesh(&out));
    let heightfield = MeshRequest::Heightfield {
        size: [8.0, 8.0],
        cells: [8, 8],
        amplitude: 1.0,
        frequency: 1.0,
    };
    let out = rig.generate(&heightfield, 1, "assets/ground.glb");
    let settings = rig.sidecar("assets/ground.glb").settings;
    assert!(settings.get("uv1").is_none(), "{settings:?}");
    assert!(rig.mesh(&out).uv1.is_empty());
}

/// The unwrap happens at import, so the recipes' pinned hashes hold: the GLB bytes (`output`) and
/// the recipe (`inputs_hash`) are what they were before 15.3 (both pinned from `main` before the
/// change; the outputs are `generators_use_no_platform_maths`'s and
/// `existing_sdf_and_heightfield_bytes_are_unchanged`'s).
#[test]
fn provenance_output_hash_is_unchanged() {
    let tile = MeshRequest::CanyonTile {
        tile: 3,
        of: TILES,
        cells: [40, 16],
    };
    let cases = [
        (
            rock(),
            77,
            "assets/rock.glb",
            "acb403c29ad9f0890f3de6c835945b01ba25621b4fdb48960eda992ac0343cab",
            "e2f0ddcf75f0075e693a514168b305dc4e97939027199ad4b34bf0b159c87ccb",
        ),
        (
            tile,
            Canyon::M4.seed,
            "assets/tile.glb",
            "a40a007c5d1d955da1351999122af186385c42da6dbf548ceab4cb382147ddf2",
            "65a60cb8bcd5b4e10f789bcefcbece59541ce6709914d1ac0233d77f5cafedbb",
        ),
        (
            blob(),
            0,
            "assets/blob.glb",
            "9d998622ec1fc8effdf58fdc806b41935bc7e1e4921dc0d79894f865617c84a5",
            "9b6b7f91c3f17915436c78b9e1301b1bb2495513ad79565a231ebc6062827438",
        ),
    ];
    let mut rig = Rig::new();
    let (mut want, mut got) = (Vec::new(), Vec::new());
    for (request, seed, path, output, inputs) in cases {
        let out = rig.generate(&request, seed, path);
        let p = rig.sidecar(path).provenance.expect("provenance");
        assert_eq!(out["inputs_hash"], p.inputs_hash.as_str(), "{path}");
        want.push((path, Some(output.to_owned()), inputs.to_owned()));
        got.push((path, p.output, p.inputs_hash));
    }
    assert_eq!(got, want);
}

/// The M4 canyon's ground strips, generated from `Canyon::M4`'s recipes, import with a unique
/// `uv1`. The import time is reported (M15's bar is 1 s per 100k triangles), not asserted.
#[test]
fn canyon_tiles_get_uv1() {
    let mut rig = Rig::new();
    let tiles: Vec<_> = Canyon::M4
        .assets()
        .into_iter()
        .filter(|a| matches!(a.request, MeshRequest::CanyonTile { .. }))
        .collect();
    assert_eq!(tiles.len(), TILES as usize);
    let (mut triangles, mut import) = (0, std::time::Duration::ZERO);
    for asset in &tiles {
        let started = Instant::now();
        let out = rig.generate(&asset.request, asset.seed, &asset.path);
        let m = rig.mesh(&out);
        import += started.elapsed();
        triangles += m.indices.len() / 3;
        assert_unique_uv1(&asset.path, &m);
    }
    eprintln!(
        "canyon tiles: {} triangles generated and imported with uv1 in {:.2} s ({:.2} s per 100k)",
        triangles,
        import.as_secs_f64(),
        import.as_secs_f64() * 100_000.0 / triangles as f64
    );
}
