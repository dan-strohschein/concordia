//! The M8 quarry (`examples/m8-quarry`, phase 8.11b), the proving ground the M8 gate plays on: a
//! fresh copy restores its generated meshes and loads; the gate wall is about 2,000 bricks with
//! its bottom course anchored; firing the launcher by injected input breaks the wall; the
//! mannequin walks with both garments simulating; and restoring is deterministic.

use std::collections::BTreeMap;

use concordia_assets::{AssetRef, MeshRenderer, Sidecar};
use concordia_cloth::{ClothStatus, WornGarment};
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_destruction::{Breakable, Fragment};
use concordia_gen::mesh::MeshRequest;
use concordia_gen::texture::{Mask, Pattern, TextureRequest};
use concordia_physics::{BodyKind, RigidBody};
use concordia_scene::builtin::Transform;
use concordia_tests::quarry::{self, Quarry};
use serde_json::json;

/// The generated files, as the builder makes them.
const GENERATED: [&str; 6] = [
    "assets/garments/cape.glb",
    "assets/garments/skirt.glb",
    "assets/meshes/ball.glb",
    "assets/meshes/ground.glb",
    "assets/meshes/wall.glb",
    "assets/textures/glow.png",
];

/// Every fragment in play: (entity, fragment, rigid body kind).
fn fragments(q: &Quarry) -> Vec<(EntityId, Fragment, BodyKind)> {
    let play = q.play();
    play.entity_ids_sorted()
        .into_iter()
        .filter_map(|e| {
            let f = play.get::<Fragment>(e)?.clone();
            let kind = play.get::<RigidBody>(e).map(|b| b.kind)?;
            Some((e, f, kind))
        })
        .collect()
}

fn translation(q: &Quarry, e: EntityId) -> Vec3 {
    q.play()
        .get::<Transform>(e)
        .expect("a transform")
        .translation
}

/// A clean copy (no meshes, no DDC) restores the five generated meshes and the chips' glow
/// texture through `gen.restore`,
/// and its scene holds the ground, the wall, the projectile, the camera, the sun and the
/// mannequin wearing its cape and skirt.
#[test]
fn quarry_restores_and_loads() {
    let q = Quarry::fresh();
    assert_eq!(q.restored["restored"], json!(GENERATED), "{}", q.restored);
    for path in GENERATED {
        assert!(q.root().join(path).exists(), "{path}");
    }
    for name in ["Ground", "Gate wall", "Projectile", "Camera", "Sun"] {
        q.named(name);
    }
    let edit = q.edit();
    let worn: Vec<String> = edit
        .entity_ids_sorted()
        .into_iter()
        .filter_map(|e| edit.get::<WornGarment>(e).map(|w| w.garment.clone()))
        .collect();
    assert_eq!(worn, [quarry::CAPE.1, quarry::SKIRT.1]);
    let wall = q.named("Gate wall");
    let breakable = edit.get::<Breakable>(wall).expect("a breakable wall");
    assert_eq!(breakable.recipe, quarry::RECIPE);
}

/// The wall is 2,025 bricks (25 courses of 40 and 25 of 41) in three k-means cluster levels; its
/// anchors are exactly the bottom course's cells (the pattern's lowest bricks); in play it is
/// one static body that stays put.
#[test]
fn quarry_wall_has_about_2000_bricks_and_its_bottom_course_anchored() {
    let mut q = Quarry::fresh();
    let inspected = q.ok("fracture.inspect", json!({"path": quarry::RECIPE}));
    let cells: Vec<u32> = inspected["pieces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["cell"].as_u64().unwrap() as u32)
        .collect();
    assert_eq!(cells.len(), quarry::BRICKS);
    let levels = inspected["recipe"]["structure"]["levels"]
        .as_array()
        .unwrap();
    assert_eq!(levels.len(), 3, "{levels:?}");
    let pattern = concordia_fracture::Pattern::Bricks {
        size: quarry::BRICK,
    };
    let half = quarry::WALL.map(|s| s / 2.0);
    let bounds = concordia_fracture::Bounds {
        min: half.map(|h| -h),
        max: half,
    };
    let sites = pattern.cells(&bounds, quarry::WALL_SEED).unwrap();
    let lowest = sites
        .iter()
        .map(|c| c.site[1])
        .fold(f32::INFINITY, f32::min);
    let bottom: Vec<u32> = cells
        .iter()
        .copied()
        .filter(|&c| sites[c as usize].site[1] == lowest)
        .collect();
    assert_eq!(bottom.len(), 40, "the bottom course is 40 bricks");
    let wall = q.named("Gate wall");
    let anchors = q.edit().get::<Breakable>(wall).unwrap().anchors.clone();
    assert_eq!(anchors, bottom);
    let started = std::time::Instant::now();
    q.step(1);
    println!(
        "play start (the wall's pieces, structure and meshes): {:?}",
        started.elapsed()
    );
    q.step(29);
    let parts = fragments(&q);
    assert_eq!(parts.len(), 1, "the wall stands whole");
    let (id, fragment, kind) = &parts[0];
    assert_eq!(fragment.pieces.len(), quarry::BRICKS);
    assert_eq!(*kind, BodyKind::Static, "it holds the anchored course");
    assert_eq!(translation(&q, *id).to_array(), quarry::WALL_AT);
}

/// Firing the launcher by injected input sends the weightless ball at the wall: before the
/// press it waits where it was placed; after it, it reaches the wall (and bounces off), its
/// impact breaks bonds and the wall splits into parts, bricks fall loose, and the anchored
/// course stays where it stood.
#[test]
fn quarry_firing_the_launcher_hits_and_breaks_the_wall() {
    let mut q = Quarry::fresh();
    let ball = q.named("Projectile");
    q.step(20);
    let waiting = translation(&q, ball);
    assert!(
        waiting.distance(Vec3::from(quarry::BALL_AT)) < 1e-4,
        "the ball waits in the launcher: {waiting}"
    );
    assert_eq!(fragments(&q).len(), 1);
    q.fire(20);
    let mut nearest = f32::INFINITY;
    for _ in 0..90 {
        q.step(1);
        nearest = nearest.min(translation(&q, ball).z);
    }
    let reach = quarry::WALL[2] / 2.0 + quarry::BALL.0 + 0.05;
    assert!(
        nearest < reach,
        "the ball reached the wall: {nearest} m from it"
    );
    let parts = fragments(&q);
    let pieces: usize = parts.iter().map(|(_, f, _)| f.pieces.len()).sum();
    assert_eq!(pieces, quarry::BRICKS, "every brick is in one part");
    assert!(parts.len() > 3, "the wall split into {} parts", parts.len());
    let loose = parts
        .iter()
        .filter(|(_, _, k)| *k == BodyKind::Dynamic)
        .count();
    assert!(loose > 2, "bricks came loose: {loose}");
    let anchored = parts
        .iter()
        .find(|(_, f, _)| f.pieces.contains(&0))
        .expect("the part holding the first anchored brick");
    assert_eq!(anchored.2, BodyKind::Static);
    assert_eq!(translation(&q, anchored.0).to_array(), quarry::WALL_AT);
}

/// The mannequin walks its `Walk` clip, and both garments simulate in play: each reports its
/// solved ticks, its anchors and free vertices that leave the skin, with no error; the walk
/// moves the body's pose.
#[test]
fn quarry_mannequin_walks_with_both_garments_simulating() {
    let mut q = Quarry::fresh();
    let garments: Vec<EntityId> = {
        let edit = q.edit();
        edit.entity_ids_sorted()
            .into_iter()
            .filter(|&e| edit.get::<WornGarment>(e).is_some())
            .collect()
    };
    let body = q
        .edit()
        .get::<concordia_scene::builtin::Parent>(garments[0])
        .expect("worn on the body")
        .0;
    q.step(60);
    let pose_at = |q: &Quarry| {
        format!(
            "{:?}",
            q.play().get::<concordia_anim::Pose>(body).expect("a pose")
        )
    };
    let early = pose_at(&q);
    q.step(60);
    assert_ne!(pose_at(&q), early, "the walk moves the pose");
    for g in garments {
        let status: ClothStatus = q.play().get::<ClothStatus>(g).cloned().expect("solved");
        assert_eq!(status.error, None, "{status:?}");
        assert!(status.ticks >= 100, "{status:?}");
        assert!(
            status.anchors > 0 && status.anchors < status.vertices,
            "{status:?}"
        );
        assert!(status.max_from_skin > 0.01, "the cloth moves: {status:?}");
        assert!(status.max_from_skin <= quarry::FREE + 1e-3, "{status:?}");
    }
}

/// Restoring is deterministic: two clean copies make the same bytes, equal to every sidecar's
/// recorded hash; the chips' texture is a radially masked glow; the meshes' recipes are the
/// spec's (the panels bound by joint name to the mannequin's skin, the model folded into their
/// inputs); and the scene's meshes are those files.
#[test]
fn quarry_restoring_is_deterministic() {
    let (a, b) = (Quarry::fresh(), Quarry::fresh());
    let mut recipes = BTreeMap::new();
    for path in GENERATED {
        let (x, y) = (
            std::fs::read(a.root().join(path)).unwrap(),
            std::fs::read(b.root().join(path)).unwrap(),
        );
        assert_eq!(x, y, "{path}");
        let sidecar = Sidecar::read(&Sidecar::path_for(&a.root().join(path))).unwrap();
        let recipe = sidecar.provenance.expect("a recipe");
        assert_eq!(
            recipe.output.as_deref(),
            Some(concordia_gen::restore::output_hash(&x).as_str()),
            "{path}"
        );
        if path.ends_with(".png") {
            let texture: TextureRequest = serde_json::from_value(recipe.request.clone()).unwrap();
            assert_eq!(
                (texture.pattern, texture.mask),
                (Pattern::Flat, Some(Mask::Radial)),
                "{path}: the chips' soft glow"
            );
            continue;
        }
        let request: MeshRequest = serde_json::from_value(recipe.request.clone()).unwrap();
        recipes.insert(path, (request, recipe));
    }
    assert_eq!(
        recipes["assets/garments/cape.glb"].0,
        MeshRequest::ClothPanel(quarry::cape_panel())
    );
    assert_eq!(
        recipes["assets/garments/skirt.glb"].0,
        MeshRequest::ClothPanel(quarry::skirt_panel())
    );
    assert_eq!(
        recipes["assets/meshes/wall.glb"].0,
        MeshRequest::Box { size: quarry::WALL }
    );
    let model = std::fs::read(a.root().join(quarry::MODEL)).unwrap();
    let source = (
        quarry::MODEL.to_owned(),
        concordia_gen::restore::output_hash(&model),
    );
    let cape = &recipes["assets/garments/cape.glb"].1;
    let want = concordia_gen::inputs_hash(
        &cape.provider,
        cape.provider_version,
        &cape.request,
        cape.seed,
        &[source],
    );
    assert_eq!(
        cape.inputs_hash, want,
        "the model is one of the panel's inputs"
    );
    let edit = a.edit();
    for e in edit.entity_ids_sorted() {
        let Some(MeshRenderer { mesh, .. }) = edit.get::<MeshRenderer>(e) else {
            continue;
        };
        let AssetRef::Asset { id, .. } = mesh else {
            continue;
        };
        let db = a.engine.state::<concordia_assets::AssetDb>().unwrap();
        let path = db
            .path_of(*id)
            .map(|p| p.to_string_lossy().replace('\\', "/"));
        let path = path.unwrap_or_default();
        assert!(
            GENERATED.contains(&path.as_str()) || path == quarry::MODEL,
            "{e}: {path}"
        );
    }
}

/// M11 11.8b: the quarry's small-debris burst (`vfx/small_debris.vfx.ron`) is valid against the
/// built-in modules, canonical, and draws with the quarry's dust material.
#[test]
fn quarry_small_debris_burst_effect_is_valid_and_canonical() {
    let dir = quarry::project();
    let text = std::fs::read_to_string(dir.join("vfx/small_debris.vfx.ron")).unwrap();
    let effect = concordia_sparx::read_effect_with(&text, &concordia_sparx::NoAssetModules)
        .unwrap_or_else(|d| panic!("{d:?}"));
    assert_eq!(
        concordia_sparx::format::write_effect(&effect).unwrap(),
        text
    );
    assert!(effect.emitters.contains_key("chips"));
    let dust = Sidecar::read(&dir.join("materials/dust.material.ron.import.ron")).unwrap();
    assert!(text.contains(&format!("asset:{}", dust.id)));
}

/// The follow-up to 11.8b: a burst from a moving piece flies with it. The quarry's effect, run on
/// the CPU reference (`ReferenceSim`, Spawn stack only, so velocities are as spawned) with the
/// parameters destruction passes for a brick moving at `linear` and spinning at `angular`, blown
/// along −z: the particles' mean velocity is the brick's plus the cone's mean along the blow,
/// within [`BURST_MEAN_BOUND`]; without the motion it is the cone's alone.
#[test]
fn quarry_debris_burst_flies_with_the_piece_it_broke_from() {
    use concordia_sparx::format::{ParamValue, Value};
    use concordia_sparx::reference::{ReferenceRun, ReferenceSim};
    let dir = quarry::project();
    let text = std::fs::read_to_string(dir.join("vfx/small_debris.vfx.ron")).unwrap();
    let mut effect = concordia_sparx::read_effect_with(&text, &concordia_sparx::NoAssetModules)
        .unwrap_or_else(|d| panic!("{d:?}"));
    for name in concordia_destruction::BURST_MOTION_PARAMS {
        assert!(
            effect.params.contains_key(name),
            "the effect declares {name}"
        );
    }
    let chips = effect.emitters.get_mut("chips").expect("the chips emitter");
    chips.update_stack.clear();
    let (slowest, fastest, angle) = cone_args(chips);
    let cone = (slowest + fastest) / 2.0 * (1.0 + angle.cos()) / 2.0;
    let blow = Vec3::new(0.0, 0.0, -1.0);
    let mean_velocity = |linear: Vec3, angular: Vec3| {
        let lit = |v: Vec3| ParamValue::Lit(Value::Float3(v.to_array()));
        let params = BTreeMap::from([
            ("linear".to_owned(), lit(linear)),
            ("angular".to_owned(), lit(angular)),
            ("blow".to_owned(), lit(blow)),
        ]);
        let run = ReferenceRun {
            params,
            ..ReferenceRun::new(1)
        };
        let mut sim = ReferenceSim::new(&effect, &run).unwrap();
        sim.step(&BTreeMap::from([("chips".to_owned(), 4096u32)]))
            .unwrap();
        let set = sim.particles();
        let particles = &set.emitters["chips"].particles;
        assert_eq!(particles.len(), 4096);
        let sum = particles.iter().fold(Vec3::ZERO, |s, p| {
            let Value::Float3(v) = p.attributes["velocity"] else {
                panic!("a velocity");
            };
            s + Vec3::from_array(v)
        });
        sum / particles.len() as f32
    };
    let (linear, angular) = (Vec3::new(0.4, 1.0, -3.0), Vec3::new(0.0, 2.0, 0.0));
    let moving = mean_velocity(linear, angular);
    let still = mean_velocity(Vec3::ZERO, Vec3::ZERO);
    let off = |got: Vec3, want: Vec3| (got - want).length();
    println!(
        "burst mean velocity: moving {moving} (off by {}), still {still} (off by {}), cone mean {cone}",
        off(moving, linear + blow * cone),
        off(still, blow * cone)
    );
    assert!(
        off(moving, linear + blow * cone) <= BURST_MEAN_BOUND,
        "{moving}"
    );
    assert!(off(still, blow * cone) <= BURST_MEAN_BOUND, "{still}");
    assert!(
        off(moving - still, linear) <= BURST_MEAN_BOUND,
        "the brick's velocity carries over: {}",
        moving - still
    );
}

/// The chips' `init_velocity_cone` speeds and angle (literals), so the expected mean follows the
/// content.
fn cone_args(chips: &concordia_sparx::format::Emitter) -> (f32, f32, f32) {
    use concordia_sparx::format::{ParamValue, Value};
    let cone = chips
        .spawn_stack
        .iter()
        .find(|m| m.module == "builtin:vfx-module/init_velocity_cone")
        .expect("the chips' velocity cone");
    let arg = |name: &str| match cone.args.get(name) {
        Some(ParamValue::Lit(Value::F32(v))) => *v,
        other => panic!("the cone's {name} is a literal: {other:?}"),
    };
    (arg("slowest"), arg("fastest"), arg("angle"))
}

/// How far a 4,096-particle burst's mean velocity may be from its expected mean (m/s): the cone's
/// sampling error and the spin's `ω × position` over a 0.2 m sphere. Measured: 0.0073 moving,
/// 0.0015 still (seed 0; 0.0103 and 0.0063 with the wider 0.9 rad cone before the M11 post-close
/// tuning).
const BURST_MEAN_BOUND: f32 = 0.025;

/// The follow-up to 11.8b, break bursts on in the quarry: the shot raises chips at its breaks, on
/// top of the bricks. Each break raises one (`BrokenBondBurst`, with its effect and no body),
/// thrown away from the shooter as the bricks it frees are, and the bursts' particles stay within
/// `[destruction.break_burst] max_particles` every tick.
#[test]
fn quarry_the_shot_raises_break_bursts_thrown_with_the_bricks() {
    use concordia_destruction::BrokenBondBurst;
    let mut q = Quarry::fresh();
    let project = concordia_app::Project::load(q.root()).unwrap();
    let max = {
        let d = project.manifest.destruction.as_ref().unwrap();
        u64::from(
            d.break_burst
                .as_ref()
                .expect("break bursts on")
                .max_particles
                .get(),
        )
    };
    q.fire(20);
    let mut seen: BTreeMap<EntityId, BrokenBondBurst> = BTreeMap::new();
    let mut peak = 0u64;
    for tick in 1..=90 {
        q.step(1);
        let play = q.play();
        let alive: Vec<(EntityId, BrokenBondBurst)> = play
            .entity_ids_sorted()
            .into_iter()
            .filter_map(|e| Some((e, play.get::<BrokenBondBurst>(e)?.clone())))
            .collect();
        let particles: u64 = alive.iter().map(|(_, b)| u64::from(b.particles)).sum();
        assert!(
            particles <= max,
            "tick {tick}: {particles} particles over {max}"
        );
        peak = peak.max(particles);
        for (id, b) in alive {
            assert!(play.get::<concordia_sparx::engine::VfxEffect>(id).is_some());
            assert!(play.get::<RigidBody>(id).is_none(), "presentation only");
            assert!(play.get::<Fragment>(id).is_none(), "presentation only");
            seen.entry(id).or_insert(b);
        }
    }
    assert!(!seen.is_empty(), "the shot raised break bursts");
    // The bursts that freed bricks carry their push: away from the shooter (−z), as the bricks.
    let thrown: Vec<&BrokenBondBurst> = seen.values().filter(|b| b.thrown != Vec3::ZERO).collect();
    assert!(
        !thrown.is_empty(),
        "the breaks that freed bricks threw chips"
    );
    for b in &thrown {
        assert!(
            b.blow.z < 0.0 && b.thrown.z < 0.0,
            "away from the shooter: {b:?}"
        );
    }
    println!(
        "break bursts: {} ({} throwing bricks), {} particles in all, {peak} alive at most; \
         thrown {:?} m/s",
        seen.len(),
        thrown.len(),
        seen.values().map(|b| b.particles).sum::<u32>(),
        thrown.iter().map(|b| b.thrown.z).collect::<Vec<_>>()
    );
}
