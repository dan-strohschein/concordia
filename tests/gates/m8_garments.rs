//! M8 gate, item 4 (phase 8.11c), on the quarry (`examples/m8-quarry`) through the Engine API:
//! the mannequin walking its `Walk` clip wears a cape and a skirt solved on the GPU (ADR-0183's
//! deterministic mode). Over 300 frames no vertex leaves its max distance, no free vertex sinks
//! into a body proxy deeper than the garment's thickness, the GPU stays within 8.8b's bound of the
//! CPU reference, and a golden of the walking caped mannequin passes. The solver's GPU time per
//! character is recorded (`ClothStatus.gpu_ms`), not gated (Q8).
//!
//! GPU parts skip without a GPU unless `CONCORDIA_REQUIRE_GPU=1`.

use std::sync::Arc;

use concordia_anim::{AnimLibrary, Pose};
use concordia_assets::Skinned;
use concordia_cloth::{BodyProxies, ClothStatus, Garment, Map, Primitive, WornGarment};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};
use concordia_scene::builtin::{Parent, world_transform};
use concordia_testkit::golden::assert_golden_on;
use concordia_tests::quarry::{self, Quarry};
use serde_json::{Value, json};

use crate::m8_destruction::{capture, spawn_camera};

/// Frames the gate watches (5 s at 60 Hz).
const FRAMES: u32 = 300;
/// The free vertices' max distance in the limits test (m), under how far the walk swings them.
const TIGHT: f32 = 0.2;
/// How far a vertex may pass its max distance (m): float rounding of the projection only.
const MAX_DISTANCE_SLACK: f32 = 1e-5;
/// GPU against CPU (8.8b, `concordia-cloth`'s `tests/gpu.rs`): 1 mm, or this many times how far
/// the CPU drifts from itself when the wearer is moved one ulp, whichever is larger. Moving cloth
/// amplifies any one-ulp difference, and Metal compiles with fast math.
const TOLERANCE: f32 = 1e-3;
const CHAOS: f32 = 4.0;

/// The garments' entities, in id order (the cape, then the skirt).
fn garments(q: &Quarry) -> Vec<EntityId> {
    let edit = q.edit();
    edit.entity_ids_sorted()
        .into_iter()
        .filter(|&e| edit.get::<WornGarment>(e).is_some())
        .collect()
}

/// The quarry with `[cloth] backend` set to `backend`.
fn quarry_on(backend: &str) -> Quarry {
    Quarry::fresh_with(
        |root| quarry::set_section(root, "cloth", &format!("backend = \"{backend}\"")),
        |_| {},
    )
}

/// A garment's simulation vertices this frame, from `cloth.vertices`.
struct Frame {
    positions: Vec<Vec3>,
    skinned: Vec<Vec3>,
    max_distance: Vec<f32>,
}

fn vec3s(v: &Value) -> Vec<Vec3> {
    let f = |p: &Value, i: usize| p[i].as_f64().expect("a number") as f32;
    v.as_array()
        .expect("vectors")
        .iter()
        .map(|p| Vec3::new(f(p, 0), f(p, 1), f(p, 2)))
        .collect()
}

fn frame(q: &mut Quarry, garment: EntityId) -> Frame {
    let out = q.ok(
        "cloth.vertices",
        json!({"entity": garment, "world": "play", "map": "max_distance"}),
    );
    let values = out["values"].as_array().expect("the map's values");
    Frame {
        positions: vec3s(&out["positions"]),
        skinned: vec3s(&out["skinned"]),
        max_distance: values.iter().map(|x| x.as_f64().unwrap() as f32).collect(),
    }
}

/// The body proxies posed by the wearer's skin this frame, in the world (as the solver poses them).
fn posed(q: &Quarry, proxies: &BodyProxies, wearer: EntityId) -> Vec<Primitive> {
    let play = q.play();
    let skin = &play.get::<Skinned>(wearer).expect("a skinned wearer").skin;
    let library = play.resource::<Arc<AnimLibrary>>().expect("animation");
    let skeleton = library.shared_skeleton(skin).expect("its skeleton");
    let at = world_transform(play, wearer).expect("placed");
    let pose = play.get::<Pose>(wearer).expect("a posed wearer");
    let palette: Vec<Mat4> = skeleton
        .palette(pose)
        .expect("a palette")
        .into_iter()
        .map(|m| at * m)
        .collect();
    proxies.pose(&palette).expect("posed proxies")
}

fn status(q: &Quarry, garment: EntityId) -> ClothStatus {
    q.play()
        .get::<ClothStatus>(garment)
        .cloned()
        .expect("the garment is solved")
}

/// Whether the GPU run is on the GPU; panics when one is required and missing.
fn on_gpu(q: &Quarry, garment: EntityId) -> bool {
    let s = status(q, garment);
    let required = std::env::var("CONCORDIA_REQUIRE_GPU").as_deref() == Ok("1");
    assert!(
        s.backend == "gpu" || !required,
        "CONCORDIA_REQUIRE_GPU=1 but solved on {s:?}"
    );
    s.backend == "gpu"
}

/// Item 4: walking for 300 frames with both garments on the GPU, no vertex passes its max
/// distance from the skin and no free vertex is deeper inside a body proxy than its garment's
/// thickness; each frame's GPU time is recorded. The quarry frees its garments to 1 m, which the
/// walk never reaches (the cape's hem swings about 0.3 m off its skin), so the free vertices' limit
/// is painted down to [`TIGHT`] first: the limit then acts, as well as the anchors' (0 m).
#[test]
fn m8_garments_stay_within_max_distance_and_out_of_the_body_on_the_gpu() {
    let started = std::time::Instant::now();
    let mut q = quarry_on("gpu");
    let worn = garments(&q);
    assert_eq!(worn.len(), 2, "a cape and a skirt");
    for path in [quarry::CAPE.1, quarry::SKIRT.1] {
        tighten(&mut q, path);
    }
    let proxies: BodyProxies = read(&q, quarry::PROXIES);
    let thickness: Vec<f32> = [quarry::CAPE.1, quarry::SKIRT.1]
        .iter()
        .map(|path| read::<Garment>(&q, path).solver.thickness)
        .collect();
    let (mut over, mut deepest, mut bound) = (f32::NEG_INFINITY, f32::NEG_INFINITY, 0usize);
    let mut ms: Vec<[f32; 2]> = Vec::new();
    for tick in 1..=FRAMES {
        q.step(1);
        if tick == 1 && !on_gpu(&q, worn[0]) {
            return;
        }
        let mut each = [0.0; 2];
        for (g, &garment) in worn.iter().enumerate() {
            let wearer = q.play().get::<Parent>(garment).expect("worn").0;
            let f = frame(&mut q, garment);
            let body = posed(&q, &proxies, wearer);
            for v in 0..f.positions.len() {
                let off = f.positions[v].distance(f.skinned[v]) - f.max_distance[v];
                over = over.max(off);
                bound += usize::from(f.max_distance[v] > 0.0 && off > -1e-4);
                assert!(
                    off <= MAX_DISTANCE_SLACK,
                    "frame {tick}: garment {g} vertex {v} is {off} m past its max distance"
                );
                if f.max_distance[v] == 0.0 {
                    continue; // an anchor: the skin itself, not simulated
                }
                let depth = -body
                    .iter()
                    .map(|c| c.distance(f.positions[v]))
                    .fold(f32::INFINITY, f32::min);
                deepest = deepest.max(depth);
                assert!(
                    depth <= thickness[g],
                    "frame {tick}: garment {g} vertex {v} is {depth} m inside the body \
                     (thickness {} m)",
                    thickness[g]
                );
            }
            let s = status(&q, garment);
            assert_eq!(s.backend, "gpu", "{s:?}");
            assert_eq!(s.error, None, "{s:?}");
            each[g] = s.gpu_ms.expect("a timed GPU step");
        }
        ms.push(each);
    }
    let per_character: Vec<f32> = ms.iter().map(|m| m[0] + m[1]).collect();
    let mean = |xs: &[f32]| xs.iter().sum::<f32>() / xs.len() as f32;
    let mut sorted = per_character.clone();
    sorted.sort_by(f32::total_cmp);
    assert!(bound > 0, "the limit acted: a free vertex reached it");
    println!(
        "garments over {FRAMES} frames: worst {over} m past a max distance ({bound} vertex-frames \
         at a free limit), deepest {deepest} m inside the body; GPU solve per character (cape + skirt) mean {} ms, median {} ms, \
         max {} ms (cape mean {} ms, skirt mean {} ms); {:?}",
        mean(&per_character),
        sorted[sorted.len() / 2],
        sorted[sorted.len() - 1],
        mean(&ms.iter().map(|m| m[0]).collect::<Vec<_>>()),
        mean(&ms.iter().map(|m| m[1]).collect::<Vec<_>>()),
        started.elapsed()
    );
}

/// Frees `garment`'s free vertices only to [`TIGHT`] (`cloth.set_map`; anchors stay at 0).
fn tighten(q: &mut Quarry, garment: &str) {
    let Map::PerVertex(limits) = read::<Garment>(q, garment).maps.max_distance else {
        panic!("{garment}: a per-vertex max distance");
    };
    let tight: Vec<f32> = limits.iter().map(|&m| m.min(TIGHT)).collect();
    assert!(tight.contains(&TIGHT), "{garment} has free vertices");
    q.ok(
        "cloth.set_map",
        json!({"path": garment, "map": "max_distance", "value": {"PerVertex": tight},
               "actor": "agent:gate"}),
    );
}

/// Item 4: over 300 frames of the walk, the GPU's garments stay within 8.8b's bound of the CPU
/// reference: 1 mm, or [`CHAOS`] times how far the CPU drifts from itself with the wearer moved
/// one ulp along x, whichever is larger.
#[test]
fn m8_garments_on_the_gpu_match_the_cpu_reference_over_300_frames() {
    let started = std::time::Instant::now();
    let gpu = run("gpu", false);
    let Some(gpu) = gpu else { return };
    let cpu = run("cpu", false).expect("the CPU run");
    let chaos = run("cpu", true).expect("the nudged CPU run");
    let (mut gpu_worst, mut chaos_worst, mut ratio) = (0.0f32, 0.0f32, 0.0f32);
    for tick in 0..FRAMES as usize {
        gpu_worst = gpu_worst.max(gap(&cpu[tick], &gpu[tick]));
        chaos_worst = chaos_worst.max(gap(&cpu[tick], &chaos[tick]));
        let bound = TOLERANCE.max(CHAOS * chaos_worst);
        ratio = ratio.max(gpu_worst / bound);
        assert!(
            gpu_worst <= bound,
            "frame {}: the GPU is {gpu_worst} m from the CPU (bound {bound} m; a one-ulp nudge \
             moves the CPU {chaos_worst} m)",
            tick + 1
        );
    }
    let moved = cpu
        .last()
        .unwrap()
        .iter()
        .zip(&cpu[0])
        .flat_map(|(a, b)| a.iter().zip(b).map(|(p, q)| p.distance(*q)))
        .fold(0.0f32, f32::max);
    assert!(moved > 0.1, "the garments move with the walk: {moved} m");
    println!(
        "GPU vs CPU over {FRAMES} frames: worst {gpu_worst} m; a one-ulp nudge moves the CPU \
         {chaos_worst} m; worst use of the bound {ratio}; {:?}",
        started.elapsed()
    );
}

/// Each frame, each garment's simulation vertices (cape, skirt) solved on `backend`; `None` when
/// the GPU run found no GPU (and none is required). `nudge` moves the wearer one ulp along x.
fn run(backend: &str, nudge: bool) -> Option<Vec<Vec<Vec<Vec3>>>> {
    let mut q = quarry_on(backend);
    if nudge {
        let body = q.named("character");
        let got = q.ok(
            "component.get",
            json!({"entity": body, "component": "Transform"}),
        );
        let mut t = got["value"].clone();
        let x = t["translation"][0].as_f64().unwrap() as f32;
        t["translation"][0] = json!(x.next_up());
        q.ok(
            "component.set",
            json!({"entity": body, "component": "Transform", "value": t, "actor": "agent:gate"}),
        );
    }
    let worn = garments(&q);
    let mut frames = Vec::new();
    for tick in 1..=FRAMES {
        q.step(1);
        if tick == 1 && backend == "gpu" && !on_gpu(&q, worn[0]) {
            return None;
        }
        frames.push(worn.iter().map(|&g| frame(&mut q, g).positions).collect());
    }
    Some(frames)
}

/// The furthest apart two runs' vertices are on one frame.
fn gap(a: &[Vec<Vec3>], b: &[Vec<Vec3>]) -> f32 {
    a.iter()
        .zip(b)
        .flat_map(|(x, y)| x.iter().zip(y).map(|(p, q)| p.distance(*q)))
        .fold(0.0, f32::max)
}

/// Item 4: a golden of the mannequin two seconds into its walk, from its sunlit side and a little
/// behind, its cape and skirt solved on the GPU in the deterministic mode and deformed on the GPU.
#[test]
fn m8_garments_golden_walking_caped_mannequin() {
    let mut q = quarry_on("gpu");
    let at = Vec3::from_array(quarry::MANNEQUIN_AT);
    let camera = spawn_camera(
        &mut q,
        at + Vec3::new(2.2, 1.3, -1.2),
        at + Vec3::new(0.0, 0.9, -0.1),
    );
    q.step(120);
    let worn = garments(&q);
    if !on_gpu(&q, worn[0]) {
        return;
    }
    let Some(image) = capture(&mut q, &camera, &[]) else {
        return;
    };
    let stats = q.ok("render.stats", json!({}));
    assert_eq!(stats["frame"]["cloth"]["garments"], 2, "{stats}");
    assert_golden_on(Some(backend()), "m8", "walking_caped_mannequin", &image);
}

fn backend() -> concordia_rhi::Backend {
    concordia_rhi_select::choose_from_env(Default::default()).expect("a valid CONCORDIA_BACKEND")
}

/// A RON document in the quarry's copy.
fn read<T: serde::de::DeserializeOwned + concordia_reflect::Reflect>(q: &Quarry, path: &str) -> T {
    let text = std::fs::read_to_string(q.root().join(path)).expect("the file");
    concordia_scene::read_document(&text).expect("a valid document")
}
