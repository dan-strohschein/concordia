//! M8 gate, items 1–3 (phase 8.11c), on the quarry (`examples/m8-quarry`) through the Engine API:
//! the launcher's projectile breaks the gate wall (hashes identical at 1, 2 and 8 threads and on
//! rerun; anchored pieces still; momentum kept at the first split; debris settled within the
//! budget; a golden of the aftermath), a strain field crumbles only the region it covers, and a
//! recorded collapse plays back within the cache's quantization.
//!
//! **The shot alone throws the bricks** (8.11c2). The anchored wall is one static body until it
//! splits, so the projectile's blow goes into the anchor and the ball bounces off; the parts the
//! blow frees get the push the anchor absorbed, along the impact's normal (8.11c used a force
//! field behind the impact instead).
//!
//! Counted in ticks, not wall-clock time (`[sim] rate_hz` is 60): the gate runs as a debug build.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use base64::Engine as _;
use concordia_api::ApiErrorKind;
use concordia_core::id::EntityId;
use concordia_core::math::{Mat3, Quat, Vec3};
use concordia_destruction::cache::turn_between;
use concordia_destruction::{DestructionSettings, Fragment};
use concordia_physics::{BodyKind, PhysicsQueries, RigidBody};
use concordia_scene::builtin::{Transform, Velocity};
use concordia_testkit::device_required;
use concordia_testkit::golden::{RgbaImage, assert_golden_on};
use concordia_tests::quarry::{self, Quarry};
use serde_json::{Value, json};

/// The play tick the launcher fires on.
const FIRE_AT: u64 = 20;
/// Ticks from firing within which the wall must first split (the ball flies 9.6 m at 30 m/s:
/// about 19 ticks; measured: the first split 22 ticks after the press).
const SPLITS_WITHIN: u32 = 40;
/// Ticks after the first split within which debris must settle: 3 s (measured: 147 ticks).
const SETTLES_WITHIN: u32 = 180;
/// Ticks debris must then stay settled.
const STAYS_SETTLED: u32 = 30;
/// Settled: slower than this (m/s) ...
const SETTLED_SPEED: f32 = 0.05;
/// ... and turning slower than this (rad/s).
const SETTLED_SPIN: f32 = 0.1;
/// How far the split may move the parts' total momentum from the whole's (kg·m/s; the wall is
/// about 31 t, so this is far below anything a wrong split velocity would give).
const MOMENTUM_EPSILON: f32 = 1e-3;
/// The cache's quantization (ADR-0181): positions to 1 mm, rotations to 0.1°.
const CACHE_STEP: f32 = 0.001;
const CACHE_ANGLE_DEG: f32 = 0.1;
/// Ticks the thread-count runs compare: the press, the hit, the splits (from tick 42) and the
/// debris flying, about 40 ticks after.
const HASHED_TICKS: u64 = FIRE_AT + 60;
/// Thrown: a loose part flew away from the shooter (along −z) at least this fast (m/s; measured:
/// 2.26 to 4.14) ...
const THROWN_SPEED: f32 = 2.0;
/// ... and ended behind the wall, at least this far past where it was (m: a brick's depth;
/// measured: 0.38 to 4.5).
const THROWN_BEHIND: f32 = 0.25;
/// At least this many loose parts must be thrown (measured: all 30).
const THROWN_PARTS: usize = 25;

/// The quarry with the launcher set to fire at [`FIRE_AT`]; `configure` runs on its engine's
/// config, and `setup` on the edit world before play starts.
fn the_shot(
    configure: impl FnOnce(&mut concordia_api::EngineConfig),
    setup: impl FnOnce(&mut Quarry),
) -> Quarry {
    let mut q = Quarry::fresh_with(|_| {}, configure);
    setup(&mut q);
    q.fire(FIRE_AT);
    q
}

/// A part of the wall in play.
#[derive(Debug, Clone)]
struct Part {
    id: EntityId,
    pieces: Vec<u32>,
    broken: Vec<u32>,
    kind: BodyKind,
    mass: f32,
    at: Transform,
    velocity: Velocity,
}

/// Every fragment in play, by id.
fn parts(q: &Quarry) -> Vec<Part> {
    let play = q.play();
    play.entity_ids_sorted()
        .into_iter()
        .filter_map(|id| {
            let f = play.get::<Fragment>(id)?;
            let body = play.get::<RigidBody>(id)?;
            Some(Part {
                id,
                pieces: f.pieces.clone(),
                broken: f.broken.clone(),
                kind: body.kind,
                mass: body.mass.unwrap_or(0.0),
                at: *play.get::<Transform>(id)?,
                velocity: play.get::<Velocity>(id).copied().unwrap_or_default(),
            })
        })
        .collect()
}

/// The wall's pieces that hold its anchored cells.
fn anchored_pieces(q: &mut Quarry) -> BTreeSet<u32> {
    let wall = q.named("Gate wall");
    let anchors = q
        .edit()
        .get::<concordia_destruction::Breakable>(wall)
        .expect("a breakable wall")
        .anchors
        .clone();
    let inspected = q.ok("fracture.inspect", json!({"path": quarry::RECIPE}));
    let pieces = inspected["pieces"].as_array().expect("pieces").clone();
    let set: BTreeSet<u32> = pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| anchors.contains(&(p["cell"].as_u64().unwrap() as u32)))
        .map(|(i, _)| i as u32)
        .collect();
    assert_eq!(set.len(), anchors.len(), "every anchor is a piece");
    set
}

/// The wall's pose as placed.
fn placed() -> Transform {
    Transform {
        translation: Vec3::from_array(quarry::WALL_AT),
        ..Transform::default()
    }
}

/// Every anchored piece lies in a static part still exactly where the wall was placed.
fn assert_anchored_still(parts: &[Part], anchored: &BTreeSet<u32>, tick: u64) {
    for &piece in anchored {
        let part = parts
            .iter()
            .find(|p| p.pieces.binary_search(&piece).is_ok())
            .unwrap_or_else(|| panic!("tick {tick}: anchored piece {piece} is in no part"));
        assert_eq!(
            part.kind,
            BodyKind::Static,
            "tick {tick}: piece {piece} anchored"
        );
        assert_eq!(
            (part.at.translation, part.at.rotation),
            (placed().translation, placed().rotation),
            "tick {tick}: anchored piece {piece} moved"
        );
    }
}

/// Parts split off the wall: the debris, as `[destruction]` counts it against its budget (every
/// fragment but the breakable itself, the anchored remainder included).
fn debris(parts: &[Part], wall: EntityId) -> Vec<&Part> {
    parts.iter().filter(|p| p.id != wall).collect()
}

fn settled(p: &Part) -> bool {
    p.kind != BodyKind::Dynamic
        || (p.velocity.linear.length() < SETTLED_SPEED
            && p.velocity.angular.length() < SETTLED_SPIN)
}

/// Total linear momentum and mass of `parts`.
fn momentum(parts: &[&Part]) -> (Vec3, f32) {
    parts.iter().fold((Vec3::ZERO, 0.0), |(p, m), part| {
        let v = match part.kind {
            BodyKind::Dynamic => part.velocity.linear,
            _ => Vec3::ZERO,
        };
        (p + v * part.mass, m + part.mass)
    })
}

/// Item 1: the projectile, fired by injected input, hits the wall and breaks it. Every tick the
/// anchored pieces stay exactly where the wall stood and the debris stays within the budget; on
/// the tick of the first split the parts carry the whole's mass and momentum; the shot alone
/// throws loose parts out behind the wall, away from the shooter; and the debris settles within
/// [`SETTLES_WITHIN`] ticks and stays settled.
#[test]
fn m8_destruction_the_projectile_breaks_the_wall() {
    let started = std::time::Instant::now();
    let mut q = the_shot(|_| {}, |_| {});
    let wall = q.named("Gate wall");
    let ball = q.named("Projectile");
    let anchored = anchored_pieces(&mut q);
    let budget = DestructionSettings::default().max_debris as usize;
    q.step(FIRE_AT as u32);
    let whole = parts(&q);
    assert_eq!(whole.len(), 1, "the wall stands whole before the shot");
    assert_anchored_still(&whole, &anchored, FIRE_AT);
    let mut before = whole;
    let mut tick = FIRE_AT;
    let mut nearest = f32::INFINITY;
    // To the first split.
    let split_at = loop {
        q.step(1);
        tick += 1;
        nearest = nearest.min(q.play().get::<Transform>(ball).unwrap().translation.z);
        let now = parts(&q);
        assert_anchored_still(&now, &anchored, tick);
        if now.len() > 1 {
            assert_momentum_kept(&before, &now, tick);
            before = now;
            break tick;
        }
        assert!(
            tick < FIRE_AT + u64::from(SPLITS_WITHIN),
            "the wall never split ({SPLITS_WITHIN} ticks)"
        );
        before = now;
    };
    let reach = quarry::WALL[2] / 2.0 + quarry::BALL.0 + 0.05;
    assert!(nearest < reach, "the ball reached the wall: {nearest} m");
    // Then until the debris has settled and stayed so.
    let mut calm_since: Option<u64> = None;
    let mut fastest: f32 = 0.0;
    // Each loose part's fastest speed away from the shooter (−z).
    let mut away: BTreeMap<EntityId, f32> = BTreeMap::new();
    let end = split_at + u64::from(SETTLES_WITHIN + STAYS_SETTLED);
    while tick < end {
        q.step(1);
        tick += 1;
        let now = parts(&q);
        assert_anchored_still(&now, &anchored, tick);
        let loose = debris(&now, wall);
        assert!(
            loose.len() <= budget,
            "tick {tick}: {} debris over the budget of {budget}",
            loose.len()
        );
        let speeds = loose.iter().map(|p| p.velocity.linear.length());
        fastest = speeds.fold(fastest, f32::max);
        for p in loose.iter().filter(|p| p.kind == BodyKind::Dynamic) {
            let v = away.entry(p.id).or_insert(0.0);
            *v = v.max(-p.velocity.linear.z);
        }
        match (loose.iter().all(|p| settled(p)), calm_since) {
            (true, None) => calm_since = Some(tick),
            (false, _) => calm_since = None,
            _ => {}
        }
        before = now;
    }
    let calm = calm_since.expect("the debris settled");
    assert!(
        calm <= split_at + u64::from(SETTLES_WITHIN),
        "settled {} ticks after the first split (budget {SETTLES_WITHIN})",
        calm - split_at
    );
    let broken: BTreeSet<u32> = before.iter().flat_map(|p| p.broken.clone()).collect();
    let pieces: usize = before.iter().map(|p| p.pieces.len()).sum();
    assert_eq!(pieces, quarry::BRICKS, "every brick is in one part");
    let loose: Vec<&Part> = before
        .iter()
        .filter(|p| p.kind == BodyKind::Dynamic)
        .collect();
    assert!(
        loose.len() > 3,
        "the wall broke into loose parts: {}",
        loose.len()
    );
    let thrown: Vec<(f32, f32)> = loose
        .iter()
        .map(|p| {
            (
                away.get(&p.id).copied().unwrap_or(0.0),
                p.at.translation.z - placed().translation.z,
            )
        })
        .filter(|&(speed, z)| speed >= THROWN_SPEED && z <= -THROWN_BEHIND)
        .collect();
    assert!(
        thrown.len() >= THROWN_PARTS,
        "the shot threw {} loose parts out behind the wall at {THROWN_SPEED} m/s or more \
         (want {THROWN_PARTS}): {thrown:?}",
        thrown.len()
    );
    let mut flung: Vec<f32> = away.values().copied().collect();
    flung.sort_by(|a, b| b.total_cmp(a));
    println!(
        "the shot: first split {} ticks after the press; {} bonds broke into {} parts ({} loose); \
         {} thrown behind the wall; fastest away from the shooter {:?} m/s; the fastest flew at \
         {fastest} m/s; settled {} ticks after the split; {:?} in all",
        split_at - FIRE_AT,
        broken.len(),
        before.len(),
        loose.len(),
        thrown.len(),
        &flung[..flung.len().min(8)],
        calm - split_at,
        started.elapsed()
    );
}

/// The parts on the tick of a split carry the mass and momentum of what they split from (`before`,
/// the tick earlier; the anchored wall is static, so its momentum is zero), within ε.
fn assert_momentum_kept(before: &[Part], now: &[Part], tick: u64) {
    let gone: Vec<&Part> = before
        .iter()
        .filter(|b| !now.iter().any(|n| n.id == b.id))
        .collect();
    assert_eq!(gone.len(), 1, "tick {tick}: one fragment split");
    let made: Vec<&Part> = now
        .iter()
        .filter(|n| !before.iter().any(|b| b.id == n.id))
        .collect();
    assert!(made.len() > 1, "tick {tick}: it split into parts");
    let (whole, whole_mass) = momentum(&gone);
    let (sum, mass) = momentum(&made);
    assert!(
        (mass - whole_mass).abs() <= whole_mass * 1e-5,
        "tick {tick}: the parts weigh {mass} kg, the whole {whole_mass} kg"
    );
    assert!(
        (sum - whole).length() <= MOMENTUM_EPSILON,
        "tick {tick}: the parts' momentum {sum} against the whole's {whole} (kg·m/s)"
    );
    println!(
        "first split: {} parts of {whole_mass} kg; momentum {sum} against {whole}",
        made.len()
    );
}

/// Item 1: the world hash every tick through the shot is identical with the engine (its job
/// system and Jolt) on 1, 2 and 8 threads, and on a rerun.
#[test]
fn m8_destruction_hash_is_identical_at_1_2_and_8_threads_and_on_rerun() {
    let started = std::time::Instant::now();
    let runs: Vec<(usize, Vec<String>)> = [1, 2, 8, 8]
        .into_iter()
        .map(|threads| (threads, hashes(threads)))
        .collect();
    let (_, first) = &runs[0];
    for (threads, run) in &runs[1..] {
        let differ = first.iter().zip(run).position(|(a, b)| a != b);
        assert_eq!(
            differ, None,
            "at {threads} threads the hash differs from 1 thread's at tick {differ:?}"
        );
    }
    println!(
        "{} runs of {HASHED_TICKS} ticks: {:?}",
        runs.len(),
        started.elapsed()
    );
}

/// The hash after each tick of the shot, on `threads` threads; checks the wall split.
fn hashes(threads: usize) -> Vec<String> {
    let n = NonZeroUsize::new(threads).expect("threads");
    let mut q = the_shot(|config| config.threads = n, |_| {});
    let hashes: Vec<String> = (0..HASHED_TICKS)
        .map(|_| {
            let step = q.ok("sim.step", json!({"ticks": 1}));
            step["world_hash"].as_str().expect("a hash").to_owned()
        })
        .collect();
    let physics = q.play().resource::<PhysicsQueries>().expect("physics");
    assert_eq!(physics.threads(), n, "Jolt steps on the engine's threads");
    assert_eq!(q.engine.threads(), n);
    assert!(parts(&q).len() > 3, "the window holds the break");
    hashes
}

/// Item 1: a golden of the aftermath, two seconds after the shot, from behind the wall and to the
/// side (the shot throws the bricks away from the shooter): the hole, and the debris behind it.
#[test]
fn m8_destruction_golden_aftermath() {
    let mut camera = Value::Null;
    let mut q = the_shot(
        |_| {},
        |q| camera = spawn_camera(q, Vec3::new(4.5, 3.0, -8.5), Vec3::new(-0.5, 1.2, -1.5)),
    );
    q.step(FIRE_AT as u32 + 120);
    assert!(parts(&q).len() > 3, "the wall broke");
    let Some(image) = capture(&mut q, &camera, &[]) else {
        return;
    };
    match check_aftermath(&image) {
        Ok(line) => println!("{line}"),
        Err(e) => panic!("{e}"),
    }
}

/// The aftermath against its golden on the backend under test: within the suite's tolerance,
/// or, for a known gap on this backend (`tests/golden/m4_reference/m8_golden_gaps.ron`), within
/// its record on both the mean and the p99 FLIP. `Ok` with a line for the log.
fn check_aftermath(image: &RgbaImage) -> Result<String, String> {
    use concordia_testkit::golden::{Golden, GoldenError};
    use concordia_tests::known_gap::{GateGaps, judge};
    const NAME: &str = "quarry_aftermath";
    let backend = backend();
    let path = concordia_tests::repo_root().join("tests/golden/m4_reference/m8_golden_gaps.ron");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let gaps = GateGaps::from_text(&text)?;
    let (mean_bar, p99_bar) = (gaps.bar("flip_mean")?, gaps.bar("flip_p99")?);
    let golden = Golden::from_env();
    let fail = |e: GoldenError| format!("golden m8/{NAME} on {backend:?}: {e}");
    let (Some(mean_gap), Some(p99_gap)) = (
        mean_bar.on_backend(backend.as_str()).get(NAME),
        p99_bar.on_backend(backend.as_str()).get(NAME),
    ) else {
        assert_golden_on(Some(backend), "m8", NAME, image);
        return Ok(format!("{NAME}: meets the tolerance"));
    };
    let tolerance = golden
        .tolerance_on(Some(backend), "m8", NAME)
        .map_err(fail)?;
    if (mean_bar.limit, p99_bar.limit) != (tolerance.mean, tolerance.p99) {
        return Err(format!(
            "{NAME}: the gaps file's limits {} / {} aren't the suite's tolerance {} / {} on {backend:?}",
            mean_bar.limit, p99_bar.limit, tolerance.mean, tolerance.p99
        ));
    }
    let score = match golden.check_on(Some(backend), "m8", NAME, image) {
        Ok(score) => score,
        Err(GoldenError::Mismatch { score, .. }) => score,
        Err(e) => return Err(fail(e)),
    };
    let mean = judge(
        NAME,
        score.mean,
        tolerance.mean,
        Some(mean_gap),
        gaps.margin,
    )?;
    let p99 = judge(NAME, score.p99, tolerance.p99, Some(p99_gap), gaps.margin)?;
    Ok(format!("{mean}; p99 {p99}"))
}

/// Item 2: a strain field over a block of the wall (no shot) breaks every bond whose centre it
/// covers and no other, so the bricks inside come loose and the rest stand.
#[test]
fn m8_fields_a_strain_field_crumbles_only_the_region_it_covers() {
    let started = std::time::Instant::now();
    let mut q = Quarry::fresh();
    // A block about 1.5 m wide and 1 m tall, through the wall, left of centre and clear of its
    // edges. Its faces fall between bond centres (which lie on a 1/16 m grid), so none sits on one.
    let (centre, half) = (Vec3::new(-2.0, 3.5, 0.0), Vec3::new(0.78, 0.53, 0.5));
    q.ok(
        "entity.spawn",
        json!({"actor": "agent:gate", "components": {
            "Transform": {"translation": centre.to_array(), "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Field": {"shape": {"Box": {"half_extents": half.to_array()}}, "falloff": "None",
                      "effect": "Strain", "magnitude": 1.0e5, "duration": 0.0}
        }}),
    );
    let bonds = bond_centres(&mut q);
    let inside = |c: Vec3| ((c - centre).abs() - half).max_element() < 0.0;
    let covered: BTreeSet<u32> = (0..bonds.len() as u32)
        .filter(|&k| inside(bonds[k as usize]))
        .collect();
    assert!(
        covered.len() > 50,
        "the block covers bonds: {}",
        covered.len()
    );
    // 64 bonds break a tick at most: a second is ample.
    q.step(60);
    let now = parts(&q);
    let broken: BTreeSet<u32> = now.iter().flat_map(|p| p.broken.clone()).collect();
    let outside: Vec<u32> = broken.difference(&covered).copied().collect();
    let held: Vec<u32> = covered.difference(&broken).copied().collect();
    assert!(
        outside.is_empty(),
        "bonds outside the field broke: {outside:?}"
    );
    assert!(held.is_empty(), "bonds inside the field held: {held:?}");
    let loose = now.iter().filter(|p| p.kind == BodyKind::Dynamic).count();
    let wall = now.iter().filter(|p| p.kind == BodyKind::Static).count();
    assert_eq!(wall, 1, "the rest stands as one anchored part");
    assert!(loose > 10, "the bricks inside came loose: {loose}");
    println!(
        "strain field: {} bonds covered, all broken, none outside; {loose} loose parts; {:?}",
        covered.len(),
        started.elapsed()
    );
}

/// Each of the wall's bonds' centre in the world (the midpoint of its pieces' centres, where
/// fields and impacts strain it), in bond order.
fn bond_centres(q: &mut Quarry) -> Vec<Vec3> {
    let (recipe, stored) = concordia_fracture::load(&mut q.engine, quarry::RECIPE).expect("loads");
    let structure =
        concordia_fracture::structure(&stored.fracture, &recipe.structure).expect("structure");
    let piece_of_cell: BTreeMap<u32, usize> = stored
        .fracture
        .pieces
        .iter()
        .enumerate()
        .map(|(i, p)| (p.cell, i))
        .collect();
    let centre = |cell: u32| {
        Vec3::from_array(
            structure.pieces[piece_of_cell[&cell]]
                .centre
                .map(|c| c as f32),
        )
    };
    structure
        .edges
        .iter()
        .map(|e| placed().translation + (centre(e.a) + centre(e.b)) * 0.5)
        .collect()
}

/// A part on one tick, as `query.run` reports it.
type Seen = BTreeMap<String, (Vec3, Quat)>;

/// Every entity with `marker` in play: where it is and how it is turned.
fn seen(q: &mut Quarry, marker: &str) -> Seen {
    let rows = q.rows(&[marker], &["Transform"]);
    let f = |v: &Value, i: usize| v[i].as_f64().expect("a number") as f32;
    rows.iter()
        .map(|row| {
            let t = &row["components"]["Transform"];
            let (p, r) = (&t["translation"], &t["rotation"]);
            let pose = (
                Vec3::new(f(p, 0), f(p, 1), f(p, 2)),
                Quat::from_xyzw(f(r, 0), f(r, 1), f(r, 2), f(r, 3)),
            );
            (row["id"].as_str().expect("an id").to_owned(), pose)
        })
        .collect()
}

/// Item 3: the shot's collapse (the debris thrown out), recorded with
/// `destruction.record`, plays back with
/// `destruction.play` on a new play session: the same parts every tick, each within the cache's
/// quantization (1 mm, 0.1°) of where the simulation put it.
#[test]
fn m8_caches_a_recorded_collapse_plays_back_within_quantization() {
    let started = std::time::Instant::now();
    let mut q = the_shot(|_| {}, |_| {});
    let wall = q.named("Gate wall");
    // The shot and the debris landing.
    let ticks = FIRE_AT as u32 + 100;
    q.step(1);
    q.ok(
        "destruction.record",
        json!({"action": "start", "entity": wall, "name": "shot",
               "checkpoint_every": 30, "actor": "agent:gate"}),
    );
    let recorded: Vec<Seen> = (0..ticks)
        .map(|_| {
            q.step(1);
            seen(&mut q, "Fragment")
        })
        .collect();
    let out = q.ok(
        "destruction.record",
        json!({"action": "stop", "entity": wall, "actor": "agent:gate"}),
    );
    assert_eq!(out["ticks"], ticks, "{out}");
    assert!(
        recorded.last().unwrap().len() > 3,
        "the wall broke while recording"
    );
    q.ok("sim.stop", json!({}));
    q.step(1);
    q.ok("destruction.play", json!({"entity": wall, "name": "shot"}));
    let (mut worst, mut worst_turn) = (0.0f32, 0.0f32);
    for (tick, want) in recorded.iter().enumerate() {
        q.step(1);
        let got = seen(&mut q, "Played");
        let ids = |s: &Seen| s.keys().cloned().collect::<Vec<_>>();
        assert_eq!(ids(&got), ids(want), "tick {tick}: the same parts");
        for (id, (at, turn)) in want {
            let (g_at, g_turn) = got[id];
            worst = worst.max(g_at.distance(*at));
            worst_turn = worst_turn.max(turn_between(g_turn, *turn));
            assert!(
                g_at.distance(*at) <= CACHE_STEP,
                "tick {tick} {id}: {} m off",
                g_at.distance(*at)
            );
            assert!(
                turn_between(g_turn, *turn) <= CACHE_ANGLE_DEG.to_radians(),
                "tick {tick} {id}: {} rad off",
                turn_between(g_turn, *turn)
            );
        }
    }
    println!(
        "cache: {ticks} ticks, {} parts at the end; worst {worst} m, {}°; {:?}",
        recorded.last().unwrap().len(),
        worst_turn.to_degrees(),
        started.elapsed()
    );
}

fn backend() -> concordia_rhi::Backend {
    concordia_rhi_select::choose_from_env(Default::default()).expect("a valid CONCORDIA_BACKEND")
}

/// A camera at `eye` looking at `target`, spawned in the edit world (before play); its id.
pub(crate) fn spawn_camera(q: &mut Quarry, eye: Vec3, target: Vec3) -> Value {
    let back = (eye - target).normalize();
    let right = Vec3::Y.cross(back).normalize();
    let rotation = Quat::from_mat3(&Mat3::from_cols(right, back.cross(right), back));
    q.ok(
        "entity.spawn",
        json!({"actor": "agent:gate", "components": {
            "Transform": {"translation": eye.to_array(), "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
            "Camera": {
                "clear": [0.45, 0.6, 0.8, 1.0], "exposure_ev100": 15.0, "msaa": "X4", "priority": 1,
                "projection": {"Perspective": {"far": 200.0, "fov_y": 0.8, "near": 0.1}},
                "tonemap": "AgX"
            }
        }}),
    )["id"]
        .clone()
}

/// The play world from `camera` with debug `layers`; `None` without a GPU (unless required).
pub(crate) fn capture(q: &mut Quarry, camera: &Value, layers: &[&str]) -> Option<RgbaImage> {
    let params =
        json!({"camera": camera, "width": 480, "height": 270, "world": "play", "debug": layers});
    match q.engine.call(q.session, "capture.screenshot", params) {
        Ok(shot) => {
            let png = base64::engine::general_purpose::STANDARD
                .decode(shot["image"]["data_base64"].as_str().expect("a PNG"))
                .expect("base64");
            Some(RgbaImage::from_png(&png).expect("a PNG"))
        }
        Err(e) if e.kind == ApiErrorKind::GpuUnavailable && !device_required(backend()) => None,
        Err(e) => panic!("capture.screenshot: {e:?}"),
    }
}
