//! M11 gate (`just gate M11`): Sparx particles on the sample `examples/m11-sparx` (11.0's gate
//! content, 11.13's gate). One test per gate item of the plan's "Milestone gate" and its
//! refinement ("Milestone gate, revised"). Items that need a phase not yet built fail, naming the
//! phase they wait for; they are never skipped. Perf (item 8) is `m11_sparx_perf.rs`.
//!
//! Items that pass now: 1 (format), 2 (codegen), 3 (GPU against the CPU reference), 5 (determinism
//! with and without Sparx, through a reload mid-run; the brazier hall's replay), 7 (no host waits in the
//! simulation), the spark fountain's off-screen step through `scene_sdf` (on the CPU reference),
//! and the headless load of every scene. Waiting: item 4 (11.8, 11.9 draw particles; goldens are
//! blessed on the M3 Pro) and the glass and fog item (11.8). Items 6 (the agent loop) and 9 (no
//! silent loss) run with 11.11b's `vfx.stats` and telemetry. The shard burst's script timer passes.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use base64::Engine as _;
use concordia_api::{Engine, EngineModule, WorldSel};
use concordia_core::ddc::Ddc;
use concordia_core::math::Vec3;
use concordia_core::math::camera::rh::{proj::directx, view::look_at_mat4};
use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_render::sparx::{FrameInput, SparxKernelCompiler};
use concordia_shaders::{
    CachedCompiler, CompileRequest, ShaderCompiler, ShaderError, ShaderModule, SlangToolchain,
    SlangcCompiler,
};
use concordia_sparx::codegen::{
    EmitterSource, GeneratedKernels, KernelInputs, KernelStore, KernelTarget, assemble,
    compile_kernels, layout_for,
};
use concordia_sparx::format::{ParamValue, Value};
use concordia_sparx::interface::{
    DepthImage, FrameData, SceneDepthInputs, SdfClipLevel, SdfClipmapInputs,
};
use concordia_sparx::reference::{ReferenceRun, ReferenceSim};
use concordia_sparx::{Effect, NoAssetModules, read_effect, validate_with, write_effect};
use concordia_testkit::golden::RgbaImage;
use concordia_tests::scene_build::SceneBuilder;
use concordia_tests::sparx::{self, BRAZIERS, EFFECTS, SCENES, SparxRig};
use serde_json::{Value as Json, json};

/// The golden suite of the gate scenes (`tests/golden/m11_sparx/`).
const SUITE: &str = "m11_sparx";
/// Ticks the gate scenes run before their images (4 s at 60 Hz).
const IMAGE_TICKS: u32 = 240;
/// The last ticks before an image that are drawn as frames (so particles simulate them).
const LIVE_TICKS: u32 = 90;
/// Frames an image settles before it is taken: bounced light is noisy in a view's first few dozen
/// frames, which shows as blotches in the glass room's corners (M7).
const SETTLE_FRAMES: u32 = 64;
/// Particle steps compared with the CPU reference (item 3).
const REFERENCE_TICKS: u64 = 240;
/// Seconds per particle step.
const DT: f32 = 1.0 / 60.0;
/// Item 3's bar (11.6b's: relative error over `max(|cpu|, 1)`).
const REFERENCE_TOLERANCE: f64 = 1e-4;

fn root() -> PathBuf {
    concordia_tests::repo_root()
}

/// A fresh copy of the sample (engine state left behind), restored.
fn sample_copy() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    concordia_tests::copy_example("m11-sparx", dir.path()).unwrap();
    let timer = concordia_tests::wasm_fixture_path("shard_timer").unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir_all(dir.path().join("build")).unwrap();
    std::fs::copy(timer, dir.path().join("build/shard_timer.wasm")).unwrap();
    sparx::restore(dir.path()).unwrap_or_else(|e| panic!("restoring the copy: {e}"));
    dir
}

/// Whether a device runs here (asserting one isn't required where none does).
fn gpu() -> bool {
    use concordia_rhi_select::{choose_from_env, probe};
    let Ok(backend) = choose_from_env(Default::default()) else {
        return false;
    };
    match probe(backend) {
        Ok(_) => true,
        Err(e) => {
            assert!(!concordia_testkit::device_required(backend), "{e}");
            false
        }
    }
}

/// The engine on `project`, as the gate's tool actor.
fn open(project: &Path) -> SceneBuilder {
    SceneBuilder::open(project, "tool:m11-gate", "m11-gate").unwrap()
}

/// `VfxEffect` rows of the open scene's edit world: (id, name, component).
fn effect_rows(b: &mut SceneBuilder) -> Vec<(String, String, Json)> {
    let out = b
        .call(
            "query.run",
            json!({"with": ["VfxEffect"], "select": ["VfxEffect", "Name"], "world": "edit", "limit": 1000}),
        )
        .unwrap();
    out["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["id"].as_str().unwrap().to_owned(),
                r["components"]["Name"].as_str().unwrap_or("").to_owned(),
                r["components"]["VfxEffect"].clone(),
            )
        })
        .collect()
}

/// The asset ref each effect imports as (`asset.import` on its file).
fn effect_refs(b: &mut SceneBuilder) -> BTreeMap<String, &'static str> {
    EFFECTS
        .iter()
        .map(|name| {
            let out = b
                .call(
                    "asset.import",
                    json!({"path": sparx::effect_path(name), "actor": "tool:m11-gate"}),
                )
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            (format!("asset:{}", out["id"].as_str().unwrap()), *name)
        })
        .collect()
}

/// Why a script module failed to load, if one did (`script.reload` retries failed modules and
/// reports the first failure).
fn script_failure(b: &mut SceneBuilder) -> Option<String> {
    b.call("script.reload", json!({"actor": "tool:m11-gate"}))
        .err()
        .map(|e| e.to_string())
}

/// 11.0's `m11_gate_scenes_load_headless`: every scene opens without a GPU, holds its effects,
/// every effect imports and validates with no diagnostics, every entity's parameter overrides
/// check against its effect (the campfire's `Bind` names a real field), and every script loads
/// but the shard burst's timer, whose one diagnostic is the string payload it waits for.
#[test]
fn m11_gate_scenes_load_headless() {
    let dir = sample_copy();
    let mut b = open(dir.path());
    let refs = effect_refs(&mut b);
    for scene in SCENES {
        b.call(
            "scene.open",
            json!({"path": format!("scenes/{}.scene.ron", scene.name), "discard": true}),
        )
        .unwrap_or_else(|e| panic!("{}: {e}", scene.name));
        let rows = effect_rows(&mut b);
        assert_eq!(rows.len(), scene.instances, "{}: its effects", scene.name);
        let played: BTreeSet<&str> = rows
            .iter()
            .map(|(_, name, c)| {
                let r = c["effect"].as_str().unwrap();
                *refs
                    .get(r)
                    .unwrap_or_else(|| panic!("{}: {name} plays {r}, no sample effect", scene.name))
            })
            .collect();
        assert_eq!(
            played,
            scene.effects.iter().copied().collect(),
            "{}: the effects it plays",
            scene.name
        );
        for (_, name, c) in &rows {
            let effect = sparx::effect(refs[c["effect"].as_str().unwrap()]);
            let params: BTreeMap<String, ParamValue> =
                serde_json::from_value(c["params"].clone()).unwrap();
            let problems = concordia_sparx::engine::check_effect_params(
                &params,
                &effect,
                b.engine().registry(),
            );
            assert!(problems.is_empty(), "{}: {name}: {problems:#?}", scene.name);
        }
    }
    for name in EFFECTS {
        let d = validate_with(&sparx::effect(name), &NoAssetModules);
        assert!(d.is_empty(), "{name}: {d:#?}");
    }
    if let Some(why) = script_failure(&mut b) {
        panic!("every script module loads: {why}");
    }
}

/// Item 1: every sample effect round-trips canonically and validates with no diagnostics.
#[test]
fn m11_item1_effects_round_trip_canonically_and_validate() {
    for name in EFFECTS {
        let text = sparx::effect_text(name);
        let effect = read_effect(&text).unwrap_or_else(|d| panic!("{name}: {d:#?}"));
        assert_eq!(
            write_effect(&effect).unwrap(),
            text,
            "{name} is stored canonically"
        );
        let d = validate_with(&effect, &NoAssetModules);
        assert!(d.is_empty(), "{name}: {d:#?}");
    }
}

/// `slangc` behind a counter of real compiles.
#[derive(Debug)]
struct Counting {
    inner: SlangcCompiler,
    compiles: AtomicUsize,
}

impl ShaderCompiler for Counting {
    fn compile(&self, request: &CompileRequest) -> Result<ShaderModule, ShaderError> {
        self.compiles.fetch_add(1, Ordering::SeqCst);
        self.inner.compile(request)
    }

    fn version(&self) -> &str {
        self.inner.version()
    }
}

/// Every emitter of every sample effect: (effect, emitter, its kernels).
fn generate_all(inputs: &KernelInputs) -> Vec<(String, String, GeneratedKernels)> {
    let mut out = Vec::new();
    for name in EFFECTS {
        let effect = sparx::effect(name);
        let path = sparx::effect_path(name);
        for emitter in effect.emitters.keys() {
            let source = EmitterSource {
                effect_path: &path,
                effect: &effect,
                emitter,
            };
            let layout =
                layout_for(&source, inputs).unwrap_or_else(|d| panic!("{name}#{emitter}: {d:#?}"));
            let kernels = assemble(&source, &layout, inputs)
                .unwrap_or_else(|d| panic!("{name}#{emitter}: {d:#?}"));
            out.push((name.to_owned(), emitter.clone(), kernels));
        }
    }
    out
}

/// Item 2: every gate emitter's kernels are byte-identical across runs and thread counts, compile
/// on MSL and SPIR-V through the engine's adapter, and a second compile is all cache hits.
#[test]
fn m11_item2_kernels_are_byte_identical_and_cached() {
    let inputs = KernelInputs::builtins();
    let once = generate_all(&inputs);
    for threads in [1, 4] {
        let runs: Vec<_> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..threads)
                .map(|_| s.spawn(|| generate_all(&KernelInputs::builtins())))
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for run in runs {
            assert_eq!(run, once, "{threads} threads");
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let ddc = Ddc::new(dir.path().join("ddc"));
    let store = KernelStore::in_ddc(&ddc);
    let counting = Counting {
        inner: SlangcCompiler::new(SlangToolchain::locate().expect("the Slang toolchain")),
        compiles: AtomicUsize::new(0),
    };
    let compiler = SparxKernelCompiler::new(CachedCompiler::new(counting, ddc));
    let compiles = || compiler.inner().inner().compiles.load(Ordering::SeqCst);
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        for (name, emitter, kernels) in &once {
            compile_kernels(kernels, target, &store, &compiler)
                .unwrap_or_else(|e| panic!("{name}#{emitter} on {target:?}: {e:#?}"));
        }
        let cold = compiles();
        assert!(cold > 0, "{target:?}: the first run compiles");
        for (name, emitter, kernels) in &generate_all(&inputs) {
            compile_kernels(kernels, target, &store, &compiler)
                .unwrap_or_else(|e| panic!("{name}#{emitter} on {target:?}: {e:#?}"));
        }
        assert_eq!(
            compiles(),
            cold,
            "{target:?}: the second run is all cache hits"
        );
    }
}

/// The largest relative error `|g - c| / max(|c|, 1)` of slice 0 against `cpu`'s emitter, with
/// counters, slots, ids and list order exact.
fn compare(label: &str, gpu: &sparx::SliceState, cpu: &ReferenceSim, emitter: &str) -> f64 {
    let set = cpu.particles();
    let e = &set.emitters[emitter];
    let c = e.counters;
    assert_eq!(
        &gpu.counters[..5],
        &[c.alive, c.dead, c.spawned, c.killed, c.dropped],
        "{label}: counters (alive, dead, spawned, killed, dropped)"
    );
    let order = |p: &[(u32, BTreeMap<String, Value>)]| -> Vec<(u32, Value)> {
        p.iter().map(|(s, a)| (*s, a["id"])).collect()
    };
    let cpu_order: Vec<(u32, Value)> = e
        .particles
        .iter()
        .map(|p| (p.slot, Value::U32(p.id())))
        .collect();
    assert_eq!(
        order(&gpu.particles),
        cpu_order,
        "{label}: slots and ids in list order"
    );
    assert_eq!(gpu.dead, e.dead, "{label}: the dead stack");
    let mut worst = 0.0f64;
    for ((_, g), p) in gpu.particles.iter().zip(&e.particles) {
        for (name, cv) in &p.attributes {
            for (gc, cc) in sparx::components(&g[name])
                .iter()
                .zip(sparx::components(cv))
            {
                worst = worst.max((gc - cc).abs() / cc.abs().max(1.0));
            }
        }
    }
    worst
}

/// Item 3: on the GPU, every emitter of the campfire, the glass hall's smoke column and the comet
/// matches the CPU reference after 240 ticks (compared every 20), within 11.6b's 1e-4.
#[test]
fn m11_item3_gpu_matches_the_cpu_reference() {
    let Some(mut rig) = SparxRig::new() else {
        return;
    };
    const SEED: u64 = 0x5eed_0000_0000_0b11;
    for name in ["campfire", "smoke_column", "comet_trail"] {
        let effect = sparx::effect(name);
        let params = concordia_sparx::sim::instance_params(&effect, &BTreeMap::new()).unwrap();
        for emitter in effect.emitters.keys() {
            let label = format!("{name}#{emitter}");
            let def = rig.define(name, &effect, emitter);
            let mut cpu = ReferenceSim::new(
                &single(&effect, emitter),
                &ReferenceRun {
                    seed: SEED,
                    ..ReferenceRun::new(0)
                },
            )
            .unwrap_or_else(|e| panic!("{label}: {e}"));
            let mut worst = 0.0f64;
            let mut tick = 1;
            while tick <= REFERENCE_TICKS {
                let n = (REFERENCE_TICKS + 1 - tick).min(4);
                rig.run(&FrameInput {
                    steps: &sparx::steps(tick, n, DT),
                    instances: &[sparx::instance(1, def, emitter, SEED, &params)],
                    view_proj: None,
                    interfaces: None,
                });
                for _ in 0..n {
                    cpu.step(&BTreeMap::new()).unwrap();
                }
                tick += n;
                if (tick - 1) % 20 == 0 || tick > REFERENCE_TICKS {
                    let gpu = rig.read(def).expect("a pool");
                    worst = worst.max(compare(&label, &gpu, &cpu, emitter));
                }
            }
            println!(
                "m11 item 3: {label}: max relative error {worst:.3e} over {REFERENCE_TICKS} ticks"
            );
            assert!(worst <= REFERENCE_TOLERANCE, "{label}: {worst:.3e}");
        }
    }
}

/// `effect` with only `emitter` (the GPU defines one emitter at a time).
fn single(effect: &Effect, emitter: &str) -> Effect {
    let mut one = effect.clone();
    one.emitters.retain(|name, _| name == emitter);
    one
}

/// Runs scene `name` for `ticks` and returns the scene camera's image; `strip` removes every
/// `VfxEffect` first (the same frame without particles).
fn render(project: &Path, name: &str, ticks: u32, strip: bool) -> RgbaImage {
    render_edited(project, name, ticks, &|b| {
        if strip {
            strip_effects(b, |_| true);
        }
    })
}

/// Pins the open scene's cameras post-off (ADR-0345), for checks that compare frames.
fn pin_post_off(b: &mut SceneBuilder) {
    concordia_tests::post_pin::pin_cameras(|m, p| b.call(m, p).map_err(|e| e.to_string())).unwrap();
}

/// Removes the `VfxEffect` of every effect entity whose name `drop` accepts.
fn strip_effects(b: &mut SceneBuilder, drop: impl Fn(&str) -> bool) {
    for (id, name, _) in effect_rows(b) {
        if drop(&name) {
            b.call(
                "component.remove",
                json!({"entity": id, "component": "VfxEffect", "actor": "tool:m11-gate"}),
            )
            .unwrap();
        }
    }
}

/// The id of the entity named `name` in the open scene's edit world.
fn named(b: &mut SceneBuilder, name: &str) -> String {
    let out = b
        .call(
            "query.run",
            json!({"with": ["Name"], "select": ["Name"], "world": "edit", "limit": 1000}),
        )
        .unwrap();
    out["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["components"]["Name"] == name)
        .and_then(|r| r["id"].as_str())
        .unwrap_or_else(|| panic!("no entity named {name}"))
        .to_owned()
}

/// Scene `name` after `edit`, run for `ticks`: the scene camera's image.
fn render_edited(
    project: &Path,
    name: &str,
    ticks: u32,
    edit: &dyn Fn(&mut SceneBuilder),
) -> RgbaImage {
    render_view(project, name, (ticks, "lit"), edit)
}

/// [`render_edited`] in view mode `view` (the final capture's).
fn render_view(
    project: &Path,
    name: &str,
    (ticks, view): (u32, &str),
    edit: &dyn Fn(&mut SceneBuilder),
) -> RgbaImage {
    let mut b = open(project);
    b.call(
        "scene.open",
        json!({"path": format!("scenes/{name}.scene.ron"), "discard": true}),
    )
    .unwrap();
    edit(&mut b);
    // Particles simulate only in rendered frames, and a frame of several ticks sees no movement
    // (`PerDistance` spawns nothing), so the last `LIVE_TICKS` are drawn a frame a tick (small
    // captures), as a game at the simulation rate draws them; earlier ticks only run the world.
    let live = ticks.min(LIVE_TICKS);
    b.call("sim.step", json!({"ticks": ticks - live})).unwrap();
    for _ in 0..live {
        b.call("sim.step", json!({"ticks": 1})).unwrap();
        b.call(
            "capture.screenshot",
            json!({"width": 96, "height": 54, "world": "play", "ui": false}),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    let settle = (name == "glass_and_fog").then_some(SETTLE_FRAMES);
    let shot = b
        .call(
            "capture.screenshot",
            json!({"width": 480, "height": 270, "world": "play", "ui": false, "view_mode": view, "temporal_frames": settle}),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let png = base64::engine::general_purpose::STANDARD
        .decode(shot["image"]["data_base64"].as_str().unwrap())
        .unwrap();
    RgbaImage::from_png(&png).unwrap()
}

/// The phase that draws scene `name`'s particles.
fn drawn_by(name: &str) -> &'static str {
    match name {
        "comet_trail" => "11.9 (ribbons)",
        "shard_burst" => "11.8.3 (mesh particles)",
        _ => "11.8 (sprites and the frame wiring)",
    }
}

/// Pixels whose colour the particles must change (by [`DRAWN_STEP`] or more): the shard burst's
/// 21 visible shards change ~440 at 480 × 270 on Vulkan, every other scene more than 1500.
/// Without its shards (M21 21.112) only noise of a level or two differs: 1 pixel.
const DRAWN_PIXELS: usize = 200;
/// The change in any 8-bit channel that counts a pixel as drawn over (above frame noise).
const DRAWN_STEP: u8 = 8;

/// Fails unless scene `name`'s particles change its image: [`DRAWN_PIXELS`] or more pixels of
/// the frame with its effects differ from the same frame without them by [`DRAWN_STEP`].
fn assert_particles_drawn(project: &Path, name: &str) {
    let with = render(project, name, IMAGE_TICKS, false);
    let without = render(project, name, IMAGE_TICKS, true);
    let changed = with
        .pixels()
        .chunks(4)
        .zip(without.pixels().chunks(4))
        .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) >= DRAWN_STEP))
        .count();
    assert!(
        changed >= DRAWN_PIXELS,
        "{name}: particles aren't drawn ({changed} pixels change by {DRAWN_STEP} or more over the \
         frame without effects, {DRAWN_PIXELS} wanted); waits for {}",
        drawn_by(name)
    );
}

/// Item 4: each scene at tick 240 matches its golden on this backend (mean FLIP ≤ 0.01), two runs
/// give identical images, and particles are in them. Goldens are blessed on Metal only (the M3
/// Pro; pre-release testing), and only once 11.8 and 11.9 draw particles.
#[test]
fn m11_item4_scene_images_match_their_goldens() {
    let store = concordia_testkit::golden::Golden::from_env();
    let golden = root().join("tests/golden").join(SUITE);
    let missing: Vec<&str> = SCENES
        .iter()
        .map(|s| s.name)
        .filter(|n| !golden.join(format!("{n}.png")).is_file())
        .collect();
    assert!(
        missing.is_empty() || store.is_blessing(),
        "golden missing: bless on the M3 Pro (`just bless`, Metal) once particles draw (11.8 \
         sprites and meshes, 11.9 ribbons): {missing:?}"
    );
    if !gpu() {
        return;
    }
    let dir = sample_copy();
    let backend = concordia_rhi_select::choose_from_env(Default::default()).unwrap();
    // Every scene is checked before failing, so one run writes every changed image for review.
    let mut failed = Vec::new();
    for scene in SCENES {
        assert_particles_drawn(dir.path(), scene.name);
        let image = render(dir.path(), scene.name, IMAGE_TICKS, false);
        let again = render(dir.path(), scene.name, IMAGE_TICKS, false);
        assert!(
            image.pixels() == again.pixels(),
            "{}: two runs give identical images",
            scene.name
        );
        if let Err(e) = store.check_on(Some(backend), SUITE, scene.name, &image) {
            failed.push(format!("{}: {e}", scene.name));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Item 4 in part: the campfire draws its particles (waits for 11.8; fails fast and cheaply).
#[test]
fn m11_item4_campfire_particles_are_drawn() {
    if !gpu() {
        return;
    }
    let dir = sample_copy();
    assert_particles_drawn(dir.path(), "campfire");
}

/// Item 4 in part: the shard burst's mesh particles draw (11.8.3: `Mesh` with `orient: Rotation`,
/// spun by `init_rotation` and `rotate`, lit).
#[test]
fn m11_item4_shard_burst_particles_are_drawn() {
    if !gpu() {
        return;
    }
    let dir = sample_copy();
    assert_particles_drawn(dir.path(), "shard_burst");
}

/// The `vfx_overdraw` view (11.8.3) shows the campfire's particles and nothing of the scene:
/// lit pixels with its effects, none without them.
#[test]
fn m11_vfx_overdraw_view_shows_only_particles() {
    if !gpu() {
        return;
    }
    let dir = sample_copy();
    let lit = |strip: bool| {
        let image = render_view(
            dir.path(),
            "campfire",
            (IMAGE_TICKS, "vfx_overdraw"),
            &|b| {
                if strip {
                    strip_effects(b, |_| true);
                }
            },
        );
        image
            .pixels()
            .chunks(4)
            .filter(|p| p[0] > 0 || p[1] > 0 || p[2] > 0)
            .count()
    };
    let (with, without) = (lit(false), lit(true));
    assert!(with > 100, "the campfire's particles count: {with} pixels");
    assert_eq!(
        without, 0,
        "the scene adds nothing to the particles' overdraw"
    );
}

/// Item 4 in part: the brazier hall's 128 world-space fires and the comet's head draw (11.8.1 and
/// 11.8's world-space spawning; the comet's ribbon is 11.9's).
#[test]
fn m11_item4_brazier_hall_and_comet_particles_are_drawn() {
    if !gpu() {
        return;
    }
    let dir = sample_copy();
    assert_particles_drawn(dir.path(), "brazier_hall");
    assert_particles_drawn(dir.path(), "comet_trail");
}

/// The comet trail (11.9): a ribbon spawned per metre follows the orbiting comet. With its orbit
/// graph detached the comet stands still, spawns no trail points and shows only its head; moving,
/// its ribbon lights several times more of the frame.
#[test]
fn m11_comet_trail_ribbon_follows_the_moving_comet() {
    if !gpu() {
        return;
    }
    let dir = sample_copy();
    // The extent (width and height in pixels) of what the effect lights over the bare frame.
    let extent = |image: &RgbaImage, base: &RgbaImage| {
        let w = image.width() as usize;
        let (mut lo, mut hi) = ([usize::MAX; 2], [0usize; 2]);
        let mut count = 0;
        for (i, (a, b)) in image
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(base.pixels().as_chunks::<4>().0)
            .enumerate()
        {
            if (0..3).any(|c| i32::from(a[c]) - i32::from(b[c]) > 8) {
                let p = [i % w, i / w];
                for k in 0..2 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
                count += 1;
            }
        }
        match count {
            0 => (0, 0, 0),
            _ => (hi[0] - lo[0] + 1, hi[1] - lo[1] + 1, count),
        }
    };
    // Pinned post-off (ADR-0345): the extents compare against the bare frame, which bloom and
    // auto-exposure would brighten unevenly.
    let bare = render_edited(dir.path(), "comet_trail", IMAGE_TICKS, &|b| {
        pin_post_off(b);
        strip_effects(b, |_| true);
    });
    let moving = render_edited(dir.path(), "comet_trail", IMAGE_TICKS, &pin_post_off);
    let still = render_edited(dir.path(), "comet_trail", IMAGE_TICKS, &|b| {
        pin_post_off(b);
        let id = named(b, "Comet");
        b.call(
            "component.remove",
            json!({"entity": id, "component": "graph.comet_orbit.Vars", "actor": "tool:m11-gate"}),
        )
        .unwrap();
    });
    let (trail, head) = (extent(&moving, &bare), extent(&still, &bare));
    println!(
        "m11 comet trail: lit extent moving {trail:?}, standing still {head:?} (w, h, pixels)"
    );
    assert!(head.2 > 0, "the head draws standing still");
    assert!(
        trail.0.max(trail.1) > 3 * head.0.max(head.1),
        "the ribbon trails the moving comet: it spans {trail:?} against {head:?} for the head alone"
    );
}

/// `World`-space particles spawn at their entity: the campfire's flames on an instance placed at
/// (10, 0, -6) start around it, not around the world origin. Fails until the spawn modules add the
/// emitter's origin in world space (found in 11.8.1, fixed in 11.8's world-space spawning, #274),
/// which the brazier hall's 128 fires and the comet's trail need.
#[test]
fn m11_world_space_particles_spawn_at_their_entity() {
    let Some(mut rig) = SparxRig::new() else {
        return;
    };
    let effect = sparx::effect("campfire");
    let params = concordia_sparx::sim::instance_params(&effect, &BTreeMap::new()).unwrap();
    let def = rig.define("campfire", &single(&effect, "flames"), "flames");
    let at = Vec3::new(10.0, 0.0, -6.0);
    let mut placed = sparx::instance(1, def, "flames", 3, &params);
    placed.world = concordia_core::math::Mat4::from_translation(at);
    rig.run(&FrameInput {
        steps: &sparx::steps(1, 4, DT),
        instances: &[placed],
        view_proj: None,
        interfaces: None,
    });
    let state = rig.read(def).expect("a pool");
    assert!(!state.particles.is_empty(), "flames spawned");
    let far: Vec<f32> = state
        .particles
        .iter()
        .map(|(_, a)| match a["position"] {
            Value::Float3(p) => (Vec3::from(p) - at).length(),
            other => panic!("{other:?}"),
        })
        .filter(|d| *d > 2.0)
        .collect();
    assert!(
        far.is_empty(),
        "{} of {} world-space flames spawned away from their entity (up to {:.1} m): must spawn around \
         their entity (11.8 world-space spawning)",
        far.len(),
        state.particles.len(),
        far.iter().fold(0.0f32, |a, b| a.max(*b))
    );
}

/// The `vfx` types without the module's play setup: scenes load, nothing simulates effects.
#[derive(Debug)]
struct VfxTypesOnly;

impl EngineModule for VfxTypesOnly {
    fn name(&self) -> &'static str {
        "vfx"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        concordia_sparx::engine::register_types(registry)
    }
}

/// An engine on `project` at `threads`, with Sparx running or only its types; the brazier hall
/// open.
fn hall(project: &Path, running: bool, threads: usize) -> (Engine, concordia_core::id::SessionId) {
    scene_engine(project, "brazier_hall", running, threads)
}

/// An engine on `project` at `threads`, with Sparx running or only its types; scene `name` open.
fn scene_engine(
    project: &Path,
    name: &str,
    running: bool,
    threads: usize,
) -> (Engine, concordia_core::id::SessionId) {
    let loaded = concordia_app::Project::load(project).unwrap();
    let mut config = loaded.engine_config().unwrap();
    config.threads = NonZeroUsize::new(threads).unwrap();
    config.journal.sync = false;
    if !running {
        for m in &mut config.modules {
            if m.name() == "vfx" {
                *m = Arc::new(VfxTypesOnly);
            }
        }
    }
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let mut call = |m: &str, p: Json| {
        engine
            .call(session, m, p)
            .unwrap_or_else(|e| panic!("{m}: {e:?}"))
    };
    call(
        "session.open",
        json!({"client": "m11-gate", "actor": "agent:qa"}),
    );
    call(
        "scene.open",
        json!({"path": format!("scenes/{name}.scene.ron"), "discard": true}),
    );
    (engine, session)
}

fn step(engine: &mut Engine, session: concordia_core::id::SessionId, ticks: u32) -> String {
    engine
        .call(session, "sim.step", json!({"ticks": ticks}))
        .unwrap()["world_hash"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Item 5a: the brazier hall's play-world hashes are identical with Sparx running and absent
/// (only its types registered), at 1 and 8 threads, every part of the state digest included.
#[test]
fn m11_item5_world_hash_is_identical_with_sparx_running_or_absent() {
    let dir = sample_copy();
    let (mut running, rs) = hall(dir.path(), true, 8);
    let (mut quiet, qs) = hall(dir.path(), false, 1);
    for ticks in [1, 1, 58, 240] {
        assert_eq!(
            step(&mut running, rs, ticks),
            step(&mut quiet, qs, ticks),
            "after {ticks} more ticks"
        );
    }
    let digest = |e: &Engine| e.world(WorldSel::play).unwrap().state_digest().unwrap();
    assert_eq!(digest(&running), digest(&quiet), "every part matches");
    let rows = running
        .call(
            rs,
            "query.run",
            json!({"with": ["VfxRuntime"], "world": "play", "limit": 1000}),
        )
        .unwrap();
    assert_eq!(
        rows["rows"].as_array().unwrap().len(),
        BRAZIERS,
        "every brazier's effect ran"
    );
}

/// Item 5b: a 600-tick replay of the brazier hall, recorded with Sparx running, verifies at every
/// checkpoint with Sparx running (1 and 8 threads) and absent.
#[test]
fn m11_item5_brazier_hall_replay_verifies() {
    const REPLAY: &str = "replays/brazier_hall.replay.ron";
    let dir = sample_copy();
    let (mut recorder, s) = hall(dir.path(), true, 4);
    recorder
        .call(
            s,
            "replay.record",
            json!({"path": REPLAY, "checkpoint_every": 60}),
        )
        .unwrap();
    let recorded = step(&mut recorder, s, 600);
    recorder
        .call(s, "replay.record", json!({"action": "stop"}))
        .unwrap();
    for (running, threads) in [(true, 1), (false, 8), (true, 8)] {
        let (mut engine, s) = hall(dir.path(), running, threads);
        let run = engine
            .call(s, "replay.run", json!({"path": REPLAY}))
            .unwrap();
        let label = format!("sparx running {running}, {threads} threads");
        assert_eq!(run["ok"], true, "{label}: {run}");
        assert_eq!(run["matched"], 11, "{label}: ticks 0, 60, …, 600: {run}");
        assert_eq!(run["world_hash"], recorded.as_str(), "{label}");
    }
}

/// Calls `method`, failing with the phase it waits for when the engine lacks it.
fn require_method(b: &mut SceneBuilder, method: &str, params: Json, phase: &str) -> Json {
    match b.engine().methods().get(method) {
        Some(_) => b
            .call(method, params)
            .unwrap_or_else(|e| panic!("{method}: {e}")),
        None => panic!("`{method}` doesn't exist yet: waits for {phase}"),
    }
}

/// Item 5c: hashes are unchanged while an effect reloads mid-run. The campfire plays in one run
/// whose effect file is edited after 60 ticks (11.11a's hot reload swaps its kernels; 11.11b's
/// renderer runs them under the same instance) and in one left alone; their hashes match every
/// step of the way.
#[test]
fn m11_item5_world_hash_is_unchanged_by_a_reload_mid_run() {
    let edited = sample_copy();
    let plain = sample_copy();
    let (mut a, sa) = scene_engine(edited.path(), "campfire", true, 4);
    let (mut b, sb) = scene_engine(plain.path(), "campfire", true, 4);
    // Kernels load after the first `sim.step`; the instances take them on the next one.
    for ticks in [1, 59] {
        assert_eq!(
            step(&mut a, sa, ticks),
            step(&mut b, sb, ticks),
            "before the edit"
        );
    }
    let generation = |e: &mut Engine, s| {
        let rows = e
            .call(
                s,
                "query.run",
                json!({"with": ["VfxRuntime"], "select": ["VfxRuntime"], "world": "play"}),
            )
            .unwrap();
        rows["rows"][0]["components"]["VfxRuntime"]["generation"]
            .as_u64()
            .unwrap()
    };
    let effect_ref = {
        let rows = a
            .call(
                sa,
                "query.run",
                json!({"with": ["VfxEffect"], "select": ["VfxEffect"], "world": "edit"}),
            )
            .unwrap();
        rows["rows"][0]["components"]["VfxEffect"]["effect"]
            .as_str()
            .unwrap()
            .parse::<concordia_assets::AssetRef>()
            .unwrap()
    };
    let kernels = |e: &Engine| {
        e.state::<concordia_sparx::engine::VfxState>()
            .unwrap()
            .reloads()
            .effect(&effect_ref)
            .cloned()
            .expect("the campfire's kernels were checked")
    };
    let loaded = kernels(&a);
    let before = generation(&mut a, sa);
    assert_eq!(
        before,
        generation(&mut b, sb),
        "both took the loaded kernels"
    );
    // A visible change (the smoke grows larger) with the same layout.
    let file = edited.path().join(sparx::effect_path("campfire"));
    let mut effect = read_effect(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let smoke = effect.emitters.get_mut("smoke").unwrap();
    let grow = smoke
        .update_stack
        .iter_mut()
        .find(|m| m.module.ends_with("/size_over_life"))
        .unwrap();
    grow.args
        .insert("end".into(), ParamValue::Lit(Value::Float2([2.2, 2.2])));
    std::fs::write(&file, write_effect(&effect).unwrap()).unwrap();
    // As an agent would after editing (reloads follow `asset.import` or a reported change).
    a.call(
        sa,
        "asset.import",
        json!({"path": sparx::effect_path("campfire"), "actor": "agent:qa"}),
    )
    .unwrap();
    for ticks in [1, 1, 58, 120] {
        assert_eq!(
            step(&mut a, sa, ticks),
            step(&mut b, sb, ticks),
            "after {ticks} more ticks"
        );
    }
    let reloaded = kernels(&a);
    assert_eq!(
        reloaded.outcome,
        concordia_sparx::engine::ReloadOutcome::reloaded,
        "{reloaded:#?}"
    );
    assert_eq!(reloaded.generation, loaded.generation + 1, "one reload");
    assert_eq!(
        kernels(&b).generation,
        loaded.generation,
        "the plain run never reloaded"
    );
    // 11.11b: the renderer swaps kernels under the running instance, so a reload restarts
    // nothing (`VfxRuntime::generation` counts restarts); the instance's kernels are `vfx.stats`'.
    let (ga, gb) = (generation(&mut a, sa), generation(&mut b, sb));
    assert_eq!((ga, gb), (before, before), "no instance restarted");
    let instance_kernels = |e: &mut Engine, s| {
        let stats = e.call(s, "vfx.stats", json!({})).unwrap();
        stats["instances"][0]["kernel_generation"].as_u64().unwrap()
    };
    assert_eq!(
        (instance_kernels(&mut a, sa), instance_kernels(&mut b, sb)),
        (
            u64::from(loaded.generation) + 1,
            u64::from(loaded.generation)
        ),
        "the edited run's instance took the new kernels, the plain one didn't"
    );
    let digest = |e: &Engine| e.world(WorldSel::play).unwrap().state_digest().unwrap();
    assert_eq!(digest(&a), digest(&b), "every part matches");
}

/// Item 6: the agent loop. A broken module is reported with its file and line through
/// `vfx.validate` and `vfx.stats` within 2 s, earlier kernels keep drawing, and the fix swaps in
/// without a restart. The campfire scene gains an effect using a project module the test writes;
/// frames are drawn a tick each (as a game draws them), and the module is broken, then fixed,
/// then re-imported as an agent would (`asset.import`). The times are reported (V10).
#[test]
fn m11_item6_agent_loop_reports_a_broken_module_and_swaps_the_fix() {
    let dir = sample_copy();
    let mut b = open(dir.path());
    let ok = require_method(
        &mut b,
        "vfx.validate",
        json!({"path": "vfx/campfire.vfx.ron"}),
        "11.11a (`vfx.validate`)",
    );
    assert_eq!(ok["ok"], true, "{ok}");
    require_method(&mut b, "vfx.stats", json!({}), "11.11b (`vfx.stats`)");
    if !gpu() {
        return;
    }
    const MODULE: &str = "vfx/modules/agent_tint.vfxmod.ron";
    const SOURCE: &str = "vfx/modules/agent_tint.slang";
    const EFFECT: &str = "vfx/agent.vfx.ron";
    let tint = |body: &str| {
        format!(
            "void agent_tint(in AgentTintReads r, inout AgentTintWrites w, AgentTintParams p, SparxCtx ctx)\n{{\n    {body}\n    w.size = float2(0.3, 0.3);\n}}\n"
        )
    };
    let write = |rel: &str, text: &str| {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let import = |b: &mut SceneBuilder, rel: &str| {
        b.call(
            "asset.import",
            json!({"path": rel, "actor": "agent:vfx-artist"}),
        )
        .unwrap_or_else(|e| panic!("{rel}: {e}"))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    write(
        MODULE,
        r#"ModuleDescriptor(doc: "Tints particles.", stages: [Spawn], writes: { "color": Float4, "size": Float2 })"#,
    );
    write(SOURCE, &tint("w.color = float4(1.0, 0.5, 0.1, 1.0);"));
    let module = import(&mut b, MODULE);
    write(
        EFFECT,
        &format!(
            r#"Effect(version: 1, emitters: {{ "sparks": Emitter(capacity: 512,
                bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 4.0, 2.0)), spawn: [Rate(per_second: Lit(F32(120.0)))],
                spawn_stack: [(module: "builtin:vfx-module/init_lifetime", args: {{ "shortest": Lit(F32(0.5)), "longest": Lit(F32(0.5)) }}),
                              (module: "asset:{module}", args: {{}})],
                update_stack: [(module: "builtin:vfx-module/kill_by_age")],
                renderers: [Sprite(material: "asset:01a22f9f-5512-7585-a791-3a8568fdeaab", blend: Additive, lighting: Unlit, facing: Camera, sort: None)]) }})"#
        ),
    );
    let effect = format!("asset:{}", import(&mut b, EFFECT));
    b.call(
        "scene.open",
        json!({"path": "scenes/campfire.scene.ron", "discard": true}),
    )
    .unwrap();
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Agent sparks",
            "Transform": {"translation": [0.0, 1.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "VfxEffect": {"effect": effect},
        }, "actor": "agent:vfx-artist"}),
    )
    .unwrap();
    // A tick and a small frame of the play world, then the agent effect's stats.
    let frame = |b: &mut SceneBuilder| -> Json {
        b.call("sim.step", json!({"ticks": 1})).unwrap();
        b.call(
            "capture.screenshot",
            json!({"width": 96, "height": 54, "world": "play", "ui": false}),
        )
        .unwrap();
        let stats = b.call("vfx.stats", json!({"effect": effect})).unwrap();
        stats["instances"][0].clone()
    };
    let counted = |i: &Json, key: &str| i["emitters"][0][key].as_u64();
    let mut good = Json::Null;
    for _ in 0..6 {
        good = frame(&mut b);
    }
    assert_eq!(good["reload"]["outcome"], "loaded", "{good:#}");
    assert!(
        counted(&good, "alive").is_some_and(|n| n > 0),
        "drawn: {good:#}"
    );
    let generation = good["kernel_generation"].as_u64().unwrap();

    // The agent breaks the module (line 3) and re-imports it.
    let broken_at = std::time::Instant::now();
    write(SOURCE, &tint("w.color = missing_tint;"));
    import(&mut b, MODULE);
    let check = b.call("vfx.validate", json!({"path": EFFECT})).unwrap();
    assert_eq!(check["ok"], false, "{check:#}");
    let at = |d: &Json| (d["location"]["file"].clone(), d["location"]["line"].clone());
    assert!(
        check["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| at(d) == (json!(SOURCE), json!(3))),
        "`vfx.validate` names the module's file and line: {check:#}"
    );
    let mut broken = frame(&mut b);
    while broken["reload"]["outcome"] != "failed" && broken_at.elapsed().as_secs() < 30 {
        broken = frame(&mut b);
    }
    let reported = broken_at.elapsed();
    let d = &broken["reload"]["diagnostics"];
    assert!(
        d.as_array()
            .unwrap()
            .iter()
            .any(|d| at(d) == (json!(SOURCE), json!(3))),
        "`vfx.stats` names the module's file and line: {broken:#}"
    );
    assert_eq!(
        broken["kernel_generation"].as_u64(),
        Some(generation),
        "the last good kernels"
    );
    let spawned = counted(&broken, "spawned").unwrap();
    for _ in 0..4 {
        broken = frame(&mut b);
    }
    assert!(
        counted(&broken, "spawned").unwrap() > spawned && counted(&broken, "alive").unwrap() > 0,
        "the earlier kernels keep simulating and drawing: {broken:#}"
    );

    // The fix swaps in without a restart.
    let fixed_at = std::time::Instant::now();
    write(SOURCE, &tint("w.color = float4(0.1, 0.5, 1.0, 1.0);"));
    import(&mut b, MODULE);
    let mut fixed = frame(&mut b);
    while fixed["reload"]["outcome"] != "reloaded" && fixed_at.elapsed().as_secs() < 30 {
        fixed = frame(&mut b);
    }
    let swapped = fixed_at.elapsed();
    assert_eq!(fixed["reload"]["outcome"], "reloaded", "{fixed:#}");
    assert_eq!(fixed["kernel_generation"].as_u64(), Some(generation + 1));
    assert_eq!(fixed["reload"]["diagnostics"], json!([]));
    let restarts = b
        .call(
            "query.run",
            json!({"with": ["VfxRuntime", "Name"], "select": ["VfxRuntime", "Name"], "world": "play", "limit": 100}),
        )
        .unwrap();
    let agent = restarts["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["components"]["Name"] == "Agent sparks")
        .unwrap();
    assert_eq!(
        agent["components"]["VfxRuntime"]["generation"], 0,
        "no restart: the instance kept running through both reloads"
    );
    println!(
        "m11 item 6: broken module reported in {} ms, fix swapped in {} ms (2 s budget; reported, V10)",
        reported.as_millis(),
        swapped.as_millis()
    );
}

/// Item 7: no blocking host waits in Sparx's frame path: 20 frames of the campfire's three
/// emitters through a recording device submit 20 times and never wait. (The renderer's own
/// frame with effects in it is 11.8's wiring, covered by item 4.)
#[test]
fn m11_item7_simulation_frames_never_wait_on_the_host() {
    let Some(inner) = sparx::test_device() else {
        return;
    };
    let recording = Arc::new(concordia_testkit::recording::RecordingDevice::new(inner));
    let Some(mut rig) = SparxRig::on(recording.clone()) else {
        return;
    };
    let effect = sparx::effect("campfire");
    let params = concordia_sparx::sim::instance_params(&effect, &BTreeMap::new()).unwrap();
    let defs: Vec<_> = effect
        .emitters
        .keys()
        .map(|e| (e.clone(), rig.define("campfire", &single(&effect, e), e)))
        .collect();
    recording.reset();
    let mut keep = Vec::new();
    for frame in 0..20u64 {
        let instances: Vec<_> = defs
            .iter()
            .enumerate()
            .map(|(i, (e, d))| sparx::instance(i as u64 + 1, *d, e, 3, &params))
            .collect();
        let recorded = rig
            .sim
            .frame(&FrameInput {
                steps: &sparx::steps(frame * 2 + 1, 2, DT),
                instances: &instances,
                view_proj: None,
                interfaces: None,
            })
            .unwrap();
        recording
            .submit(concordia_rhi::Submit {
                queue: concordia_rhi::QueueKind::Graphics,
                commands: &recorded.commands,
                wait: &[],
                signal: &[],
            })
            .unwrap();
        keep.extend(recorded.keep);
    }
    let (waits, submits) = (recording.host_waits(), recording.submits());
    use concordia_rhi::Device as _;
    recording.wait_idle().unwrap();
    for b in keep {
        recording.destroy_buffer(b);
    }
    assert_eq!(submits, 20, "one submit a frame");
    assert_eq!(waits, 0, "no host waits in 20 frames");
}

/// Item 9: no silent loss. The million motes' pool is full after its burst, so its rate's spawns
/// are dropped and counted on the GPU; `vfx.stats` reports them and the log names them.
#[test]
fn m11_item9_dropped_spawns_are_counted_and_reported() {
    if let Some(mut rig) = SparxRig::new() {
        let effect = sparx::effect("million_motes");
        let params = BTreeMap::new();
        let def = rig.define("million_motes", &effect, "motes");
        rig.run(&FrameInput {
            steps: &sparx::steps(1, 4, DT),
            instances: &[sparx::instance(1, def, "motes", 1, &params)],
            view_proj: None,
            interfaces: None,
        });
        let state = rig.read(def).unwrap();
        let dropped = state.counters[concordia_render::sparx::pool::counter::DROPPED];
        assert!(
            dropped > 0,
            "a full pool drops its rate's spawns and counts them"
        );
        println!("m11 item 9: {dropped} spawns dropped and counted in 4 steps");
    }
    let dir = sample_copy();
    let ring = Arc::new(concordia_core::log::LogRing::new(
        NonZeroUsize::new(1024).unwrap(),
    ));
    let subscriber = tracing_subscriber::layer::SubscriberExt::with(
        tracing_subscriber::registry(),
        ring.layer(),
    );
    tracing::subscriber::with_default(subscriber, || {
        let loaded = concordia_app::Project::load(dir.path()).unwrap();
        let mut config = loaded.engine_config().unwrap();
        config.journal.sync = false;
        config.log_ring = Some(Arc::clone(&ring));
        let mut engine = Engine::new(config).unwrap();
        let s = engine.open_session();
        let mut call = |m: &str, p: Json| {
            engine
                .call(s, m, p)
                .unwrap_or_else(|e| panic!("{m}: {e:?}"))
        };
        call(
            "session.open",
            json!({"client": "m11-gate", "actor": "agent:qa"}),
        );
        call(
            "scene.open",
            json!({"path": "scenes/million_motes.scene.ron", "discard": true}),
        );
        assert!(
            call("vfx.stats", json!({}))["instances"][0]["emitters"][0]["dropped"].is_null(),
            "nothing read back before a frame"
        );
        if !gpu() {
            return;
        }
        // Frames a tick each: the counts arrive two frames late.
        for _ in 0..6 {
            call("sim.step", json!({"ticks": 1}));
            call(
                "capture.screenshot",
                json!({"width": 96, "height": 54, "world": "play", "ui": false}),
            );
        }
        let stats = call("vfx.stats", json!({}));
        let motes = &stats["instances"][0]["emitters"][0];
        let n = |k: &str| {
            motes[k]
                .as_u64()
                .unwrap_or_else(|| panic!("{k}: {stats:#}"))
        };
        assert!(
            n("dropped") > 0,
            "`vfx.stats` reports the dropped spawns: {stats:#}"
        );
        assert_eq!(n("alive"), n("capacity"), "the pool is full: {stats:#}");
        assert_eq!(
            n("spawned"),
            n("alive") + n("killed"),
            "every spawn is accounted for: {stats:#}"
        );
        let records = call("log.tail", json!({"level": "warn", "limit": 1000}))["records"].clone();
        let named = records.as_array().unwrap().iter().any(|r| {
            r["target"] == "concordia::vfx"
                && r["message"]
                    .as_str()
                    .unwrap()
                    .starts_with("particle spawns dropped")
                && r["fields"]["emitter"] == "motes"
        });
        assert!(named, "the log names the dropping emitter: {records:#}");
        println!(
            "m11 item 9: vfx.stats reports {} dropped of {} spawn requests (frame {})",
            n("dropped"),
            n("spawned") + n("dropped"),
            stats["counts_frame"]
        );
    });
}

/// New item (glass and fog): the smoke column's sprites sort with the glass panels, are fogged,
/// are shadowed where the sun is blocked, and take bounce light from the volume within 15 % of
/// the path tracer. In the scene: its content, its particles drawn, and its light changed by the
/// fog and by the beam's shadow; the measured bars are 11.8's crate tests (below).
#[test]
fn m11_glass_and_fog_smoke_sorts_is_fogged_shadowed_and_bounce_lit() {
    let dir = sample_copy();
    let mut b = open(dir.path());
    b.call(
        "scene.open",
        json!({"path": "scenes/glass_and_fog.scene.ron", "discard": true}),
    )
    .unwrap();
    let fog = b
        .call("query.run", json!({"with": ["Fog"], "select": ["Fog"]}))
        .unwrap();
    let density = fog["rows"][0]["components"]["Fog"]["density"]
        .as_f64()
        .unwrap();
    assert!(density > 0.0, "the hall holds fog");
    let rows = effect_rows(&mut b);
    assert_eq!(rows.len(), 1, "one smoke column");
    let effect = sparx::effect("smoke_column");
    for (name, e) in &effect.emitters {
        for r in &e.renderers {
            assert!(
                matches!(
                    r,
                    concordia_sparx::format::RendererDesc::Sprite {
                        blend: concordia_sparx::format::Blend::PremultipliedAlpha,
                        lighting: concordia_sparx::format::Lighting::Lit,
                        sort: concordia_sparx::format::SortMode::ViewDepth,
                        ..
                    }
                ),
                "{name}: alpha-blended sprites sorted by view depth"
            );
        }
    }
    if !gpu() {
        return;
    }
    assert_particles_drawn(dir.path(), "glass_and_fog");
    let fogged = particle_change(dir.path(), "Fog", "Fog");
    println!("m11 glass and fog: removing the fog changes the column's light by {fogged:.4}");
    assert!(
        fogged > 0.02,
        "fog applies to the smoke column: {fogged:.4}"
    );
    let shaded = particle_change(dir.path(), "Beam", "");
    println!("m11 glass and fog: removing the beam changes the column's light by {shaded:.4}");
    assert!(
        shaded > 0.02,
        "the beam's shadow darkens the lit column: {shaded:.4}"
    );
    // Sorting between the panels, the shadow edge and the volume's bounce light at the gate's
    // bars are 11.8.1's and 11.8.2's crate tests, which `just gate-tests M11` runs:
    // `particles_sort_with_translucent_surfaces`, `lit_smoke_darkens_in_shadow`,
    // `fog_applies_to_particles` and `lit_sprite_receives_bounce_light_from_the_volume` (whose
    // 15 % bar is a measured known gap, `m9_volume_gaps.ron`, M7 7.0d).
}

/// How much the smoke column's own light (the frame with it minus the frame without it) changes
/// when entity `entity` loses `component` (or is despawned, for an empty `component`): the mean
/// absolute difference over the image, relative to the column's own light.
fn particle_change(project: &Path, entity: &str, component: &str) -> f64 {
    let without = |b: &mut SceneBuilder| {
        let id = named(b, entity);
        match component {
            "" => b.call(
                "entity.despawn",
                json!({"id": id, "actor": "tool:m11-gate"}),
            ),
            c => b.call(
                "component.remove",
                json!({"entity": id, "component": c, "actor": "tool:m11-gate"}),
            ),
        }
        .unwrap();
    };
    let column = |edit: &dyn Fn(&mut SceneBuilder)| -> Vec<f64> {
        let with = render_edited(project, "glass_and_fog", IMAGE_TICKS, &|b| edit(b));
        let bare = render_edited(project, "glass_and_fog", IMAGE_TICKS, &|b| {
            edit(b);
            strip_effects(b, |_| true);
        });
        with.pixels()
            .iter()
            .zip(bare.pixels())
            .map(|(a, b)| f64::from(*a) - f64::from(*b))
            .collect()
    };
    let as_is = column(&|_| {});
    let changed = column(&without);
    let own: f64 = as_is.iter().map(|v| v.abs()).sum();
    assert!(own > 0.0, "the column has light of its own");
    as_is
        .iter()
        .zip(&changed)
        .map(|(a, b)| (a - b).abs())
        .sum::<f64>()
        / own
}

/// The spark fountain's `scene_sdf` fountain draws in the engine's frame: Photon's clipmap binds
/// (11.8.2), so the emitter isn't left out; the frame with only it differs from the frame with no
/// effects.
#[test]
fn m11_spark_fountain_sdf_emitter_draws_in_the_frame() {
    if !gpu() {
        return;
    }
    let dir = sample_copy();
    let only_sdf = render_edited(dir.path(), "spark_fountain", IMAGE_TICKS, &|b| {
        strip_effects(b, |name| name != "Fountain (sdf)");
    });
    let none = render(dir.path(), "spark_fountain", IMAGE_TICKS, true);
    assert!(
        only_sdf.pixels() != none.pixels(),
        "the scene_sdf fountain is left out of the frame (no clipmap bound)"
    );
}

/// The shard burst: its gameplay module (`scripts/shard-timer`) raises `VfxBurst` every 1.5 s,
/// and each burst waits for its particle step in the effect's runtime.
#[test]
fn m11_shard_burst_timer_raises_bursts() {
    let dir = sample_copy();
    let mut b = open(dir.path());
    if let Some(why) = script_failure(&mut b) {
        panic!("the shard timer loads: {why}");
    }
    b.call(
        "scene.open",
        json!({"path": "scenes/shard_burst.scene.ron", "discard": true}),
    )
    .unwrap();
    // Bursts wait in the runtime only for the frames that may simulate them, so look every tick.
    let mut seen = Vec::new();
    for tick in 1..=200u32 {
        b.call("sim.step", json!({"ticks": 1})).unwrap();
        let rows = b
            .call(
                "query.run",
                json!({"with": ["VfxRuntime"], "select": ["VfxRuntime"], "world": "play"}),
            )
            .unwrap();
        for r in rows["rows"].as_array().unwrap() {
            for burst in r["components"]["VfxRuntime"]["bursts"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let step = burst["step"].as_u64().unwrap();
                if !seen.iter().any(|(s, _, _)| *s == step) {
                    assert_eq!(burst["emitter"], "shards", "{burst}");
                    assert_eq!(burst["count"], 24, "{burst}");
                    seen.push((step, tick, burst.clone()));
                }
            }
        }
    }
    let steps: Vec<u64> = seen.iter().map(|(s, _, _)| *s).collect();
    assert_eq!(
        steps.len(),
        2,
        "two bursts in 200 ticks (every 1.5 s): {seen:?}"
    );
    assert_eq!(steps[1] - steps[0], 90, "1.5 s apart at 60 Hz: {seen:?}");
}

// ---- The spark fountain's off-screen step (V7), on the CPU reference. ----

/// One axis-aligned box: centre and size.
#[derive(Debug, Clone, Copy)]
struct Block {
    center: Vec3,
    size: Vec3,
}

impl Block {
    fn distance(&self, p: Vec3) -> f32 {
        let q = (p - self.center).abs() - self.size * 0.5;
        q.max(Vec3::ZERO).length() + q.max_element().min(0.0)
    }

    /// The ray's entry `t` into the box, if it enters ahead.
    fn hit(&self, from: Vec3, dir: Vec3) -> Option<f32> {
        let lo = self.center - self.size * 0.5;
        let hi = self.center + self.size * 0.5;
        let (mut t0, mut t1) = (0.0f32, f32::INFINITY);
        for a in 0..3 {
            let (o, d) = (from[a], dir[a]);
            if d.abs() < 1e-9 {
                if o < lo[a] || o > hi[a] {
                    return None;
                }
                continue;
            }
            let (mut ta, mut tb) = ((lo[a] - o) / d, (hi[a] - o) / d);
            if ta > tb {
                std::mem::swap(&mut ta, &mut tb);
            }
            t0 = t0.max(ta);
            t1 = t1.min(tb);
        }
        (t0 <= t1).then_some(t0)
    }
}

/// The spark fountain as the scene builds it: its steps, fountains and camera, from the scene.
struct Fountain {
    steps: Vec<(String, Block)>,
    fountains: BTreeMap<String, Vec3>,
    eye: Vec3,
    forward: Vec3,
    fov_y: f32,
}

fn fountain_scene() -> Fountain {
    let dir = sample_copy();
    let mut b = open(dir.path());
    b.call(
        "scene.open",
        json!({"path": "scenes/spark_fountain.scene.ron", "discard": true}),
    )
    .unwrap();
    let rows = b
        .call("query.run", json!({"with": ["Name", "Transform"], "select": ["Name", "Transform", "Camera", "VfxEffect"], "world": "edit"}))
        .unwrap();
    let v3 = |v: &Json| {
        Vec3::new(
            v[0].as_f64().unwrap() as f32,
            v[1].as_f64().unwrap() as f32,
            v[2].as_f64().unwrap() as f32,
        )
    };
    let mut f = Fountain {
        steps: Vec::new(),
        fountains: BTreeMap::new(),
        eye: Vec3::ZERO,
        forward: Vec3::NEG_Z,
        fov_y: 1.0,
    };
    for r in rows["rows"].as_array().unwrap() {
        let c = &r["components"];
        let name = c["Name"].as_str().unwrap().to_owned();
        let t = &c["Transform"];
        let at = v3(&t["translation"]);
        if name.ends_with("step") || name == "Dais" {
            f.steps.push((
                name,
                Block {
                    center: at,
                    size: v3(&t["scale"]),
                },
            ));
        } else if !c["VfxEffect"].is_null() {
            f.fountains.insert(name, at);
        } else if !c["Camera"].is_null() {
            let q = &t["rotation"];
            let rot = concordia_core::math::Quat::from_xyzw(
                q[0].as_f64().unwrap() as f32,
                q[1].as_f64().unwrap() as f32,
                q[2].as_f64().unwrap() as f32,
                q[3].as_f64().unwrap() as f32,
            );
            f.eye = at;
            f.forward = rot * Vec3::NEG_Z;
            f.fov_y = c["Camera"]["projection"]["Perspective"]["fov_y"]
                .as_f64()
                .unwrap() as f32;
        }
    }
    assert_eq!(f.steps.len(), 3, "the dais and two steps");
    assert_eq!(f.fountains.len(), 2, "two fountains");
    f
}

/// Last frame's depth of the steps from the scene camera, in the fountain's frame (`origin`).
fn depth_inputs(f: &Fountain, origin: Vec3, size: u32) -> SceneDepthInputs {
    let eye = f.eye - origin;
    let view = look_at_mat4(eye, eye + f.forward, Vec3::Y);
    let view_proj = directx::perspective(f.fov_y, 1.0, 0.1, 50.0) * view;
    let inverse = view_proj.inverse();
    let blocks: Vec<Block> = f
        .steps
        .iter()
        .map(|(_, b)| Block {
            center: b.center - origin,
            size: b.size,
        })
        .collect();
    let mut texels = Vec::with_capacity((size * size) as usize);
    for y in 0..size {
        for x in 0..size {
            let uv = [
                (x as f32 + 0.5) / size as f32,
                (y as f32 + 0.5) / size as f32,
            ];
            let ndc =
                |z: f32| inverse.project_point3(Vec3::new(uv[0] * 2.0 - 1.0, 1.0 - uv[1] * 2.0, z));
            let (near, far) = (ndc(0.0), ndc(1.0));
            let dir = far - near;
            let t = blocks
                .iter()
                .filter_map(|b| b.hit(near, dir))
                .filter(|t| *t <= 1.0)
                .fold(f32::INFINITY, f32::min);
            texels.push(match t.is_finite() {
                true => view_proj.project_point3(near + dir * t).z,
                false => 1.0,
            });
        }
    }
    SceneDepthInputs {
        width: size,
        height: size,
        view_proj,
        camera: eye.to_array(),
        cpu: Some(DepthImage {
            width: size,
            height: size,
            texels,
        }),
    }
}

/// One clipmap level of the steps' distance, in the fountain's frame (`origin`): 0.125 m voxels,
/// 64³, over x ∈ [-4, 4], y ∈ [-4, 4], z ∈ [-1, 7] (toroidal, as the clipmap stores it).
fn sdf_inputs(f: &Fountain, origin: Vec3) -> SdfClipmapInputs {
    let (voxel, res, trunc) = (0.125f32, 64u32, 1.0f32);
    let lo = [-4.0f32, -4.0, -1.0];
    let blocks: Vec<Block> = f
        .steps
        .iter()
        .map(|(_, b)| Block {
            center: b.center - origin,
            size: b.size,
        })
        .collect();
    let mut values = vec![trunc; (res * res * res) as usize];
    let first = lo.map(|l| (l / voxel).round() as i32);
    for k in 0..res as i32 {
        for j in 0..res as i32 {
            for i in 0..res as i32 {
                let w = [first[0] + i, first[1] + j, first[2] + k];
                let p = Vec3::new(
                    (w[0] as f32 + 0.5) * voxel,
                    (w[1] as f32 + 0.5) * voxel,
                    (w[2] as f32 + 0.5) * voxel,
                );
                let d = blocks
                    .iter()
                    .map(|b| b.distance(p))
                    .fold(f32::INFINITY, f32::min);
                let at = |c: i32| c.rem_euclid(res as i32) as u32;
                values[((at(w[2]) * res + at(w[1])) * res + at(w[0])) as usize] =
                    d.clamp(-trunc, trunc);
            }
        }
    }
    SdfClipmapInputs {
        levels: vec![SdfClipLevel {
            voxel,
            res,
            trunc,
            lo,
            hi: [lo[0] + 8.0, lo[1] + 8.0, lo[2] + 8.0],
            cpu: Some(values),
        }],
    }
}

/// Every particle's (position, velocity) after each step of `effect` with `frame`'s interfaces.
fn fountain_run(effect: &Effect, frame: FrameData, ticks: u32) -> Vec<Vec<(Vec3, Vec3)>> {
    let mut sim = ReferenceSim::new(
        effect,
        &ReferenceRun {
            seed: 7,
            frame,
            ..ReferenceRun::new(0)
        },
    )
    .unwrap_or_else(|e| panic!("the fountain on the reference: {e}"));
    let f3 = |v: &Value| match v {
        Value::Float3(v) => Vec3::from(*v),
        other => panic!("{other:?}"),
    };
    (0..ticks)
        .map(|_| {
            sim.step(&BTreeMap::new()).unwrap();
            sim.particles().emitters["sparks"]
                .particles
                .iter()
                .map(|p| (f3(&p.attributes["position"]), f3(&p.attributes["velocity"])))
                .collect()
        })
        .collect()
}

/// New item (V7): the spark fountain bounces off its off-screen step through `scene_sdf`, where
/// `scene_depth` lets sparks through. On the CPU reference (11.10b's mirrors) with last frame's
/// depth and a clipmap of the scene's own steps; in the engine's frame, the depth and clipmap come
/// from the renderer (11.8's frame wiring).
#[test]
fn m11_spark_fountain_bounces_off_the_off_screen_step_through_scene_sdf() {
    let f = fountain_scene();
    let low = f.steps.iter().find(|(n, _)| n == "Low step").unwrap().1;
    // The low step is off screen: behind the camera.
    let to_low = low.center - f.eye;
    assert!(
        to_low.dot(f.forward) < 0.0,
        "the low step lies behind the camera"
    );
    let top = low.center.y + low.size.y * 0.5;
    let over_low = |origin: Vec3, p: Vec3| {
        let w = p + origin;
        (w.z - low.center.z).abs() < low.size.z * 0.5
            && (w.x - low.center.x).abs() < low.size.x * 0.5
    };
    let ticks = 150;
    let depth_origin = f.fountains["Fountain (depth)"];
    let depth = fountain_run(
        &sparx::effect("sparks_depth"),
        FrameData {
            depth: Some(depth_inputs(&f, depth_origin, 128)),
            ..FrameData::default()
        },
        ticks,
    );
    let through = depth
        .iter()
        .flatten()
        .any(|(p, _)| over_low(depth_origin, *p) && p.y + depth_origin.y < top - 0.5);
    assert!(
        through,
        "scene_depth can't see the low step: sparks fall through it"
    );

    let sdf_origin = f.fountains["Fountain (sdf)"];
    let sdf = fountain_run(
        &sparx::effect("sparks_sdf"),
        FrameData {
            depth: Some(depth_inputs(&f, sdf_origin, 128)),
            sdf: Some(sdf_inputs(&f, sdf_origin)),
            ..FrameData::default()
        },
        ticks,
    );
    let landing = (6.0f32 * 6.0 + 2.0 * 9.81 * 2.0).sqrt() * DT + 0.125;
    let mut bounced = 0;
    for (p, v) in sdf.iter().flatten() {
        let world_y = p.y + sdf_origin.y;
        if over_low(sdf_origin, *p) {
            assert!(
                world_y >= top - landing,
                "scene_sdf let a spark through the low step: y {world_y} < {top} - {landing}"
            );
            if world_y < top + 0.2 && v.y > 0.3 {
                bounced += 1;
            }
        }
    }
    assert!(bounced > 0, "sparks bounce off the off-screen low step");
    println!("m11 sdf step: {bounced} bouncing spark samples over the off-screen step");
}
