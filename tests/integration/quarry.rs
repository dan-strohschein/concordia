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
use concordia_physics::{BodyKind, RigidBody};
use concordia_scene::builtin::Transform;
use concordia_tests::quarry::{self, Quarry};
use serde_json::json;

/// The generated files, as the builder makes them.
const GENERATED: [&str; 5] = [
    "assets/garments/cape.glb",
    "assets/garments/skirt.glb",
    "assets/meshes/ball.glb",
    "assets/meshes/ground.glb",
    "assets/meshes/wall.glb",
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

/// A clean copy (no meshes, no DDC) restores the five generated meshes through `gen.restore`,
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
/// recorded hash; the sidecars' recipes are the spec's (the panels bound by joint name to the
/// mannequin's skin, the model folded into their inputs); and the scene's meshes are those files.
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
