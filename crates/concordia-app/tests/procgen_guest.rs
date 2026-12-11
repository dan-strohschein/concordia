//! M21 21.9 acceptance: a WASM gameplay module builds a level in play (a grid mesh through the
//! SDK's SurfaceTool-like builder, a material instance with a colour parameter, three omni
//! lights, a decal) and rewrites the grid's vertices every tick. It draws; it plays identically at 1 and
//! 8 threads; the play session's log replays to the same assets when the rewrites are recorded,
//! and holds only the creates when they aren't (the module makes them again on replay). Renders
//! are kept in `target/m21/21.9/` (untracked).

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine as _;
use concordia_api::{Engine, WorldSel};
use concordia_app::Project;
use concordia_assets::transient::TransientTarget;
use concordia_assets::{Builtin, TransientAssets, TransientSession};
use concordia_command::PlayLog;
use serde_json::{Value, json};

use crate::anim::device_factory;

const ACTOR: &str = "agent:test";
const SIZE: u32 = 192;

struct Stage {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
}

impl Stage {
    /// A project running the procgen guest with the renderer (which registers the lights), on
    /// `threads`.
    fn new(threads: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let manifest = "[assets]\n\n[render]\n\n[scripts]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"scripts/procgen_guest.wasm\"\n";
        std::fs::write(root.join("concordia.toml"), manifest).unwrap();
        let guest =
            concordia_tests::wasm_fixture_path("procgen_guest").unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        std::fs::copy(guest, root.join("scripts/procgen_guest.wasm")).unwrap();
        let project = Project::load(root).unwrap();
        let mut config = project.engine_config().unwrap();
        config.deterministic_ids = Some(21);
        config.threads = NonZeroUsize::new(threads).unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            _dir: dir,
            engine,
            session,
        };
        stage.ok(
            "scene.new",
            json!({"path": "scenes/level.scene.ron", "name": "Level", "actor": ACTOR}),
        );
        stage
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn spawn(&mut self, components: Value) {
        self.ok(
            "entity.spawn",
            json!({"components": components, "actor": ACTOR}),
        );
    }

    /// A level of `size`² quads.
    fn level(&mut self, size: u32, record_waves: bool) {
        self.spawn(json!({"procgen.Level": {"size": size, "record_waves": record_waves, "mesh": "", "material": ""}}));
    }

    /// Steps `ticks` (through `sim.step`, so the assets module applies the queued commands);
    /// returns the world hash.
    fn step(&mut self, ticks: u32) -> String {
        let stepped = self.ok("sim.step", json!({"ticks": ticks}));
        stepped["world_hash"].as_str().unwrap().to_owned()
    }

    fn transients(&self) -> &TransientSession {
        self.engine
            .world(WorldSel::play)
            .unwrap()
            .resource::<TransientSession>()
            .expect("a play world's transient session")
    }

    /// The world's RGBA8 pixels, saved as `target/m21/21.9/<name>.png`.
    fn capture(&mut self, name: &str) -> Vec<u8> {
        let shot = self.ok(
            "capture.screenshot",
            json!({"width": SIZE, "height": SIZE, "world": "play"}),
        );
        let png = base64::engine::general_purpose::STANDARD
            .decode(shot["image"]["data_base64"].as_str().unwrap())
            .unwrap();
        std::fs::create_dir_all(shots_dir()).unwrap();
        std::fs::write(shots_dir().join(format!("{name}.png")), &png).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut rgba).unwrap();
        rgba
    }
}

fn shots_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/m21/21.9")
}

fn at(p: [f32; 3], rotation: [f32; 4]) -> Value {
    json!({"translation": p, "rotation": rotation, "scale": [1.0, 1.0, 1.0]})
}

/// Pixels lit warm: the grid's orange base colour under the lights.
fn warm(rgba: &[u8]) -> usize {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 40 && p[0] > p[2])
        .count()
}

#[test]
fn a_guest_builds_a_level_at_run_time_and_it_draws() {
    if device_factory().is_none() {
        return;
    }
    let mut stage = Stage::new(4);
    // Above and in front of the grid, pitched down 37°, exposed for lamplight (EV100 5).
    let camera = concordia_render::Camera {
        exposure_ev100: 5.0,
        ..concordia_render::Camera::reference()
    };
    stage.spawn(json!({
        "Transform": at([0.0, 3.0, 4.0], [-0.3162, 0.0, 0.0, 0.9487]),
        "Camera": serde_json::to_value(camera).unwrap(),
    }));
    stage.level(24, true);
    stage.step(1);
    let list = stage.ok("asset.transient_list", json!({}));
    let assets = list["assets"].as_array().unwrap();
    let kinds: Vec<&str> = assets
        .iter()
        .map(|a| a["reference"].as_str().unwrap().split('/').next().unwrap())
        .collect();
    assert_eq!(kinds, ["transient:mesh", "transient:material"], "{list}");
    assert!(
        assets.iter().all(|a| a["created_by"] == "script:procgen"),
        "{list}"
    );
    let lights = stage.ok(
        "query.run",
        json!({"world": "play", "with": ["PointLight", "Transform"]}),
    );
    let rows = lights["rows"].as_array().unwrap().len();
    assert_eq!(rows, 3, "three omni lights: {lights}");

    let decals = stage.ok(
        "query.run",
        json!({"world": "play", "with": ["Decal", "Transform"]}),
    );
    let rows = decals["rows"].as_array().unwrap().len();
    assert_eq!(
        rows, 1,
        "one decal (Godot's Decal.new, M21 21.18): {decals}"
    );

    let first = stage.capture("level");
    let stats = stage.ok("render.stats", json!({}));
    assert_eq!(
        stats["frame"]["decals"], 1,
        "the script's decal is drawn: {stats}"
    );
    let lit = warm(&first);
    assert!(
        lit * 100 > first.len() / 4 * 15,
        "the lit grid covers the view: {lit} warm pixels of {}",
        first.len() / 4
    );
    stage.step(5);
    let later = stage.capture("level-later");
    let changed = first
        .as_chunks::<4>()
        .0
        .iter()
        .zip(later.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        changed > 50,
        "the per-tick vertex rewrites reach the screen: {changed} pixels changed"
    );
}

impl Stage {
    /// A pair (two surfaces, red and green) shown on an entity at `p`; returns its id.
    fn pair(&mut self, p: [f32; 3]) -> Value {
        let spawned = self.ok(
            "entity.spawn",
            json!({
                "components": {
                    "Transform": at(p, [0.0, 0.0, 0.0, 1.0]),
                    "procgen.Pair": {"meshes": [], "materials": [], "release": false},
                },
                "actor": ACTOR,
            }),
        );
        spawned["id"].clone()
    }

    /// The play world's rows with every component in `with`, those components selected.
    fn rows(&mut self, with: &[&str]) -> Vec<Value> {
        let found = self.ok(
            "query.run",
            json!({"world": "play", "with": with, "select": with}),
        );
        found["rows"].as_array().unwrap().clone()
    }
}

#[test]
fn a_guest_shows_a_two_surface_mesh_and_releasing_it_frees_every_surface() {
    let mut stage = Stage::new(4);
    let pair = stage.pair([0.0; 3]);
    stage.step(1);
    let list = stage.ok("asset.transient_list", json!({}));
    let mut kinds: Vec<&str> = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["reference"].as_str().unwrap().split('/').next().unwrap())
        .collect();
    kinds.sort_unstable();
    let expected = [
        "transient:material",
        "transient:material",
        "transient:mesh",
        "transient:mesh",
    ];
    assert_eq!(kinds, expected, "a mesh and a material per surface: {list}");
    let shown = stage.rows(&["procgen.Pair", "MeshRenderer"]);
    assert_eq!(shown.len(), 1, "surface 0 on the pair itself");
    assert_eq!(shown[0]["id"], pair);
    let fields = &shown[0]["components"];
    let meshes = fields["procgen.Pair"]["meshes"].as_array().unwrap().clone();
    let materials = fields["procgen.Pair"]["materials"].as_array().unwrap();
    assert_eq!(fields["MeshRenderer"]["mesh"], meshes[0]);
    assert_eq!(fields["MeshRenderer"]["material"], materials[0]);
    let children = stage.rows(&["Parent", "Name", "MeshRenderer"]);
    assert_eq!(children.len(), 1, "surface 1 on one child: {children:#?}");
    let child = &children[0]["components"];
    assert_eq!(child["Parent"], pair);
    assert_eq!(child["Name"], "surface 1");
    assert_eq!(child["MeshRenderer"]["mesh"], meshes[1]);
    assert_eq!(child["MeshRenderer"]["material"], materials[1]);

    stage.ok(
        "component.patch",
        json!({"entity": pair, "component": "procgen.Pair", "patch": {"release": true}, "world": "play", "actor": ACTOR}),
    );
    stage.step(1);
    let list = stage.ok("asset.transient_list", json!({}));
    assert_eq!(
        list["assets"],
        json!([]),
        "every surface and material freed"
    );
    assert!(stage.rows(&["procgen.Pair", "MeshRenderer"]).is_empty());
}

/// Pixels mostly red and mostly green.
fn red_green(rgba: &[u8]) -> (usize, usize) {
    let pixels = rgba.as_chunks::<4>().0;
    let count = |c: usize| {
        pixels
            .iter()
            .filter(|p| {
                let (hi, others) = (p[c] as u32, (0..3).filter(|&k| k != c).map(|k| p[k] as u32));
                hi > 60 && others.into_iter().all(|o| o * 2 < hi)
            })
            .count()
    };
    (count(0), count(1))
}

#[test]
fn a_two_surface_mesh_draws_each_surface_with_its_own_material() {
    if device_factory().is_none() {
        return;
    }
    let mut stage = Stage::new(4);
    // In front of the pair (x in -1..1, y in 0..1, z = 0), looking down -z.
    let camera = concordia_render::Camera {
        exposure_ev100: 0.0,
        ..concordia_render::Camera::reference()
    };
    stage.spawn(json!({
        "Transform": at([0.0, 0.5, 2.0], [0.0, 0.0, 0.0, 1.0]),
        "Camera": serde_json::to_value(camera).unwrap(),
    }));
    stage.pair([0.0; 3]);
    stage.step(1);
    let shot = stage.capture("two-surfaces");
    let (red, green) = red_green(&shot);
    let total = shot.len() / 4;
    assert!(
        red * 20 > total && green * 20 > total,
        "each surface draws in its own colour: {red} red and {green} green pixels of {total}"
    );
    let ratio = red as f32 / green as f32;
    assert!(
        (0.7..1.4).contains(&ratio),
        "the two surfaces are the same size on screen: {red} red, {green} green"
    );
}

/// The SDK's engine mirrors encode exactly as the engine types decode (ADR-0062).
#[test]
fn the_sdk_scene_mirrors_decode_as_the_engine_components() {
    use concordia_reflect::Reflect;
    use concordia_reflect::wire::WireColumn;
    use concordia_script_guest::scene;
    use concordia_script_guest::value;

    fn decoded<T: Reflect + serde::de::DeserializeOwned>(
        v: concordia_script_guest::protocol::Value,
    ) -> T {
        assert_eq!(v.name, T::type_info().name);
        WireColumn::from_bytes(T::type_info(), 1, v.data)
            .unwrap()
            .read(0)
            .unwrap()
    }
    use concordia_core::id::{DeterministicIdGen, EntityId, IdSource};
    let id: EntityId = DeterministicIdGen::new(7).next_id().unwrap();
    let parent: concordia_scene::builtin::Parent = decoded(value(&scene::Parent(id)).unwrap());
    assert_eq!(parent.0, id);
    let name: concordia_scene::builtin::Name =
        decoded(value(&scene::Name("surface 1".into())).unwrap());
    assert_eq!(name.0, "surface 1");
    let moved = scene::Transform {
        translation: concordia_core::math::Vec3::new(1.0, 2.0, 3.0),
        ..scene::Transform::default()
    };
    let transform: concordia_scene::builtin::Transform = decoded(value(&moved).unwrap());
    assert_eq!(transform.translation, moved.translation);
    let mut sdk = scene::MeshRenderer::new("builtin:mesh/cube", "builtin:material/default");
    sdk.cast_shadows = false;
    sdk.mobility = scene::Mobility::Movable;
    let engine: concordia_assets::MeshRenderer = decoded(value(&sdk).unwrap());
    assert_eq!(engine.mesh.to_string(), sdk.mesh);
    assert_eq!(engine.material.to_string(), sdk.material);
    assert!(!engine.cast_shadows);
    assert_eq!(engine.mobility, concordia_assets::Mobility::Movable);
}

/// Steps a level 12 ticks on `threads`; per tick, the world hash and the transient assets' hash.
fn run(threads: usize, record_waves: bool) -> (Vec<(String, String)>, Stage) {
    let mut stage = Stage::new(threads);
    stage.level(8, record_waves);
    let hashes = (0..12)
        .map(|_| {
            let world = stage.step(1);
            (world, stage.transients().assets.content_hash())
        })
        .collect();
    (hashes, stage)
}

/// The log's recorded ops, applied in order to an empty registry.
fn replayed(session: &TransientSession) -> String {
    let mut assets = TransientAssets::default();
    let mut target = TransientTarget {
        assets: &mut assets,
        parents: &mut Builtin,
    };
    PlayLog::replay(session.log.entries(), &mut target).unwrap();
    assets.content_hash()
}

#[test]
fn a_procedural_level_replays_identically_at_1_and_8_threads_recorded_or_not() {
    let (recorded, stage) = run(1, true);
    assert_eq!(run(8, true).0, recorded, "recorded, 1 vs 8 threads");
    let session = stage.transients();
    assert_eq!(
        session.log.entries().len(),
        2 + 12,
        "2 creates, 12 rewrites"
    );
    assert_eq!(
        replayed(session),
        recorded.last().unwrap().1,
        "the recorded log replays to the live assets"
    );

    let (regenerated, stage) = run(1, false);
    assert_eq!(run(8, false).0, regenerated, "unrecorded, 1 vs 8 threads");
    let assets = |run: &[(String, String)]| run.iter().map(|h| h.1.clone()).collect::<Vec<_>>();
    assert_eq!(
        assets(&regenerated),
        assets(&recorded),
        "the record flag changes no content"
    );
    let session = stage.transients();
    assert_eq!(
        session.log.applied(),
        2 + 12,
        "every op still takes its order"
    );
    assert_eq!(
        session.log.entries().len(),
        2,
        "only the creates are recorded"
    );
    assert_ne!(
        replayed(session),
        regenerated.last().unwrap().1,
        "the log alone lacks the rewrites: replay re-runs the module to make them"
    );
}

/// Builds a `size`² level (one tick), then rewrites it `ticks` times; the time of the build tick
/// and the mean time of a rewrite tick, through `sim.step` (guest run, staging, queue, apply).
fn timed(size: u32, ticks: u32) -> (Duration, Duration) {
    let mut stage = Stage::new(4);
    stage.level(size, false);
    let start = Instant::now();
    stage.step(1);
    let build = start.elapsed();
    let start = Instant::now();
    stage.step(ticks);
    (build, start.elapsed() / ticks)
}

#[test]
fn perf_smoke_procgen_guest() {
    // 71² quads: 10,082 triangles, made from the guest in one create.
    let (build, _) = timed(71, 1);
    // 99² quads: 10,000 vertices rewritten every tick in one patch.
    let (_, rewrite) = timed(99, 20);
    println!(
        "procgen perf: a 10,082-triangle mesh built by a WASM guest in {build:?} (its tick); 10,000 vertices rewritten in {rewrite:?} per tick"
    );
    let (build_ms, rewrite_ms) = match cfg!(debug_assertions) {
        true => (1000, 200),
        false => (60, 15),
    };
    assert!(
        build < Duration::from_millis(build_ms),
        "build {build:?} ≥ {build_ms} ms"
    );
    assert!(
        rewrite < Duration::from_millis(rewrite_ms),
        "rewrite {rewrite:?} ≥ {rewrite_ms} ms per tick"
    );
}
