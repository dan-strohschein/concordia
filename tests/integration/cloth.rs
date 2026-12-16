//! M8 8.10a: garments in play. A cape worn by the fixture mannequin (`concordia_tests::caped`)
//! is solved each tick from its wearer's skinning, among its body proxies, and drawn through a
//! presentation-only `ClothRenderer`; agents read its `ClothStatus`. Cloth is cosmetic
//! (ADR-0183): the world hash is the same with or without it.

use std::sync::Arc;

use concordia_anim::{AnimLibrary, Pose, skin_vertices};
use concordia_assets::Skinned;
use concordia_core::math::{Mat4, Vec3};
use concordia_tests::caped::{ACTOR, Caped, FREE, GARMENT};
use serde_json::json;

const CPU: &str = "[cloth]\nbackend = \"cpu\"\n";

/// The cape's free vertices (all but its anchors) in the world.
fn free(rig: &Caped) -> Vec<Vec3> {
    let drawn = rig.drawn_world().expect("the cape is drawn by its cloth");
    (0..drawn.len())
        .filter(|v| !rig.anchors.contains(v))
        .map(|v| drawn[v])
        .collect()
}

fn mean(points: &[Vec3]) -> Vec3 {
    points.iter().sum::<Vec3>() / points.len() as f32
}

fn step(rig: &mut Caped, ticks: u32) {
    rig.ok("sim.step", json!({"ticks": ticks}));
}

#[test]
fn cloth_a_garment_on_a_posed_wearer_falls_and_drapes() {
    let mut rig = Caped::new(CPU);
    step(&mut rig, 1);
    let blown = mean(&free(&rig));
    step(&mut rig, 239);
    let hanging = free(&rig);
    let rest = mean(&hanging);
    assert!(blown.y - rest.y > 0.1, "it fell: from {blown} to {rest}");
    assert!(
        rest.z - blown.z > 0.1,
        "towards the back it hangs on: {blown} to {rest}"
    );
    let status = rig.status().expect("agents see its state");
    assert_eq!(status.ticks, 240, "{status:?}");
    assert!(status.colliders > 0, "the body proxies: {status:?}");
    assert!(status.max_speed < 0.2, "it has come to rest: {status:?}");
    // Draped on the body: no vertex inside it, and some resting against it.
    let body = rig.proxies_at_rest();
    let depth = |p: Vec3| {
        body.iter()
            .map(|c| c.distance(p))
            .fold(f32::INFINITY, f32::min)
    };
    let closest = hanging
        .iter()
        .map(|p| depth(*p))
        .fold(f32::INFINITY, f32::min);
    assert!(closest > 0.0, "a vertex is inside the body ({closest} m)");
    let touching = hanging.iter().filter(|p| depth(**p) < 0.03).count();
    assert!(
        touching > 3,
        "{touching} vertices rest on the back (nearest {closest} m; {} anchors; {status:?}; {blown} {rest})",
        rig.anchors.len()
    );
}

#[test]
fn cloth_a_garment_follows_its_wearer() {
    let mut rig = Caped::new(CPU);
    step(&mut rig, 60);
    let body = rig.body.clone();
    let start = rig.ok(
        "component.get",
        json!({"entity": body, "component": "Transform", "world": "play"}),
    );
    let mut at = start.clone();
    let x0 = start["value"]["translation"][0].as_f64().unwrap();
    let bind: Vec<Vec3> = rig
        .sim
        .positions
        .iter()
        .map(|p| Vec3::from_array(*p))
        .collect();
    // The free vertices' mean x relative to the wearer, standing.
    let relative = |rig: &Caped| mean(&free(rig)).x - rig.wearer().w_axis.x;
    let standing = relative(&rig);
    let mut lag: f32 = 0.0;
    for tick in 1..=180u32 {
        // Walks 1.2 m along +x over a second, then stands.
        let x = x0 + 0.02 * f64::from(tick.min(60));
        at["value"]["translation"][0] = json!(x);
        rig.ok(
            "component.set",
            json!({"entity": body, "component": "Transform", "value": at["value"], "world": "play", "actor": ACTOR}),
        );
        step(&mut rig, 1);
        let drawn = rig.drawn_world().unwrap();
        let wearer = rig.wearer();
        let skin: Vec<Vec3> = bind.iter().map(|p| wearer.transform_point3(*p)).collect();
        // The cape stays on its skin and within its free distance of it.
        for v in &rig.anchors {
            assert!(
                drawn[*v].distance(skin[*v]) < 1e-4,
                "tick {tick}: anchor {v}"
            );
        }
        let far = drawn
            .iter()
            .zip(&skin)
            .map(|(p, s)| p.distance(*s))
            .fold(0.0, f32::max);
        assert!(far <= FREE + 1e-3, "tick {tick}: {far} m from its skin");
        if tick <= 60 {
            lag = lag.min(relative(&rig) - standing);
        }
    }
    assert!(lag < -0.01, "the cape trails as its wearer walks ({lag} m)");
    let settled = relative(&rig) - standing;
    assert!(
        settled.abs() < 0.02,
        "and swings back behind it ({settled} m)"
    );
}

#[test]
fn cloth_its_anchors_stay_on_the_skin_while_the_wearer_walks() {
    let mut rig = Caped::new(CPU);
    let body = rig.body.clone();
    let walk = format!("asset:{}#clip/Character|Walk", rig.model);
    rig.ok(
        "component.set",
        json!({"entity": body, "component": "AnimPlayer", "value": {"clip": walk}, "actor": ACTOR}),
    );
    // Each anchor's render vertex: the cape vertex at the same bind position.
    let render: Vec<usize> = rig
        .anchors
        .iter()
        .map(|&v| {
            let at = Vec3::from_array(rig.sim.positions[v]);
            (0..rig.cape_mesh.positions.len())
                .find(|&r| Vec3::from_array(rig.cape_mesh.positions[r]).distance(at) < 1e-6)
                .expect("an anchor is a render vertex")
        })
        .collect();
    let mut moved: f32 = 0.0;
    for tick in 1..=90 {
        step(&mut rig, 1);
        let play = rig.play();
        let owner = Caped::id(&rig.body);
        let skin = &play.get::<Skinned>(owner).unwrap().skin;
        let skeleton = play
            .resource::<Arc<AnimLibrary>>()
            .unwrap()
            .shared_skeleton(skin)
            .unwrap();
        let wearer = rig.wearer();
        let palette: Vec<Mat4> = skeleton
            .palette(play.get::<Pose>(owner).unwrap())
            .unwrap()
            .into_iter()
            .map(|m| wearer * m)
            .collect();
        let skinned = skin_vertices(&rig.cape_mesh, &palette).unwrap().positions;
        let drawn = rig.drawn_world().unwrap();
        for (&v, &r) in rig.anchors.iter().zip(&render) {
            let off = drawn[v].distance(skinned[r]);
            assert!(
                off < 1e-4,
                "tick {tick}: anchor {v} is {off} m off the skin"
            );
            let rest = wearer.transform_point3(Vec3::from_array(rig.cape_mesh.positions[r]));
            moved = moved.max(skinned[r].distance(rest));
        }
    }
    assert!(moved > 0.02, "the walk moves the anchors ({moved} m)");
}

#[test]
fn cloth_the_world_hash_is_the_same_with_or_without_cloth() {
    let walking = |rig: &mut Caped| {
        let body = rig.body.clone();
        let walk = format!("asset:{}#clip/Character|Walk", rig.model);
        rig.ok(
            "component.set",
            json!({"entity": body, "component": "AnimPlayer", "value": {"clip": walk}, "actor": ACTOR}),
        );
    };
    let mut rig = Caped::new(CPU);
    walking(&mut rig);
    let mut rig = rig.reopen(CPU);
    let with: Vec<_> = (0..120).map(|_| rig.engine.step_play(1).unwrap()).collect();
    let status = rig.status().expect("solved");
    assert!(status.max_from_skin > 0.05, "the cloth moved: {status:?}");
    let mut rig = rig.reopen("[cloth]\nsimulate = false\n");
    let without: Vec<_> = (0..120).map(|_| rig.engine.step_play(1).unwrap()).collect();
    assert!(rig.drawn().is_none(), "not solved: drawn skinned");
    assert_eq!(with, without, "cloth never changes the world hash");
}

#[test]
fn cloth_agents_read_a_garments_state_in_play() {
    let mut rig = Caped::new(CPU);
    step(&mut rig, 30);
    let rows = rig.ok(
        "query.run",
        json!({"with": ["WornGarment"], "select": ["ClothStatus"], "world": "play"}),
    );
    let status = &rows["rows"][0]["components"]["ClothStatus"];
    assert_eq!(status["backend"], "cpu", "{rows}");
    assert_eq!(status["ticks"], 30);
    assert_eq!(
        status["vertices"].as_u64(),
        Some(rig.sim.positions.len() as u64)
    );
    assert_eq!(status["anchors"].as_u64(), Some(rig.anchors.len() as u64));
    assert!(status["colliders"].as_u64().unwrap() > 0, "{status}");
    assert!(status["error"].is_null(), "{status}");
    assert!(
        status["gpu_ms"].is_null(),
        "no GPU time on the CPU: {status}"
    );
}

#[test]
fn cloth_a_garment_that_does_not_load_is_drawn_skinned() {
    let mut rig = Caped::new(CPU);
    let cape = rig.cape.clone();
    rig.ok(
        "component.set",
        json!({"entity": cape, "component": "WornGarment",
               "value": {"garment": "garments/missing.garment.ron", "proxies": null}, "actor": ACTOR}),
    );
    step(&mut rig, 10);
    assert!(
        rig.drawn().is_none() && rig.status().is_none(),
        "skipped, play goes on"
    );
}

/// M21 21.6 (ADR-0442): an inactive wearer's cloth is kept but not solved; active again, the
/// same cloth carries on.
#[test]
fn cloth_an_inactive_wearer_is_not_solved_until_active_again() {
    let mut rig = Caped::new(CPU);
    step(&mut rig, 10);
    let cape = rig.cape.clone();
    let inactive =
        json!({"entity": cape, "component": "Inactive", "world": "play", "actor": ACTOR});
    rig.ok("component.add", inactive.clone());
    let positions = |rig: &Caped| rig.drawn().expect("drawn by its cloth").positions;
    let before = positions(&rig);
    step(&mut rig, 20);
    let held = rig.status().expect("its last state is kept");
    assert_eq!(held.ticks, 10, "not solved while inactive: {held:?}");
    assert_eq!(positions(&rig), before, "not moved while inactive");
    rig.ok("component.remove", inactive);
    step(&mut rig, 5);
    let resumed = rig.status().expect("solved again");
    assert_eq!(
        resumed.ticks, 15,
        "the same cloth, not restarted: {resumed:?}"
    );
    assert_ne!(positions(&rig), before, "it moves again");
}

#[test]
fn cloth_garments_are_solved_on_the_gpu_when_there_is_one() {
    let mut rig = Caped::new("[cloth]\nbackend = \"gpu\"\n");
    step(&mut rig, 120);
    let status = rig.status().unwrap();
    let gpu = status.backend == "gpu";
    let required = std::env::var("CONCORDIA_REQUIRE_GPU").as_deref() == Ok("1");
    assert!(
        gpu || !required,
        "CONCORDIA_REQUIRE_GPU=1 but solved on {status:?}"
    );
    if !gpu {
        return;
    }
    let mut cpu = Caped::new(CPU);
    step(&mut cpu, 120);
    let (a, b) = (mean(&free(&rig)), mean(&free(&cpu)));
    assert!(
        a.distance(b) < 0.05,
        "the GPU drapes it like the CPU: {a} {b}"
    );
    assert!(status.error.is_none(), "{status:?}");
    let ms = status.gpu_ms.expect("the GPU step's time");
    assert!(ms > 0.0 && ms < 1000.0, "{status:?}");
}

#[test]
fn cloth_proxies_fit_the_body() {
    let rig = Caped::new(CPU);
    let body = rig.proxies_at_rest();
    assert!(body.len() >= 10, "a proxy per bone: {}", body.len());
    // Every box corner of the mannequin lies near some proxy (a box's corners stand out of the
    // capsule fitted through it; proxies in the wrong space would be metres off).
    let db_mesh = rig.body_mesh.clone();
    let far = db_mesh
        .positions
        .iter()
        .map(|p| rig.to_world.transform_point3(Vec3::from_array(*p)))
        .map(|p| {
            body.iter()
                .map(|c| c.distance(p))
                .fold(f32::INFINITY, f32::min)
        })
        .fold(0.0, f32::max);
    assert!(far < 0.15, "a body vertex is {far} m from every proxy");
}

/// The cape after four seconds with a backstop of `radius` painted on every vertex (none: 0):
/// how far its free vertices fell on average, and the nearest any came to the body.
fn draped_with_backstop(radius: f32) -> (f32, f32) {
    let mut rig = Caped::new(CPU);
    rig.ok(
        "cloth.set_map",
        json!({"path": GARMENT, "map": "backstop_radius", "value": {"Uniform": radius}, "actor": ACTOR}),
    );
    step(&mut rig, 1);
    let blown = mean(&free(&rig));
    step(&mut rig, 239);
    let hanging = free(&rig);
    let body = rig.proxies_at_rest();
    let nearest = hanging
        .iter()
        .flat_map(|p| body.iter().map(|c| c.distance(*p)))
        .fold(f32::INFINITY, f32::min);
    (blown.y - mean(&hanging).y, nearest)
}

#[test]
fn cloth_a_painted_backstop_holds_the_cape_off_the_back() {
    // The cape's skinned normals face away from the body, so its backstop is on the body's side.
    // Measured (8.16): unbacked it falls 0.111 m onto the back (0.010 m off it, the thickness);
    // with 5 cm spheres it holds its pose (0.0001 m) 0.026 m off the body.
    let (fell, nearest) = draped_with_backstop(0.0);
    let (held, kept) = draped_with_backstop(0.05);
    assert!(
        fell > 0.05 && nearest < 0.015,
        "unbacked it drapes on the back: {fell} m, {nearest} m"
    );
    assert!(
        held < fell / 4.0,
        "the backstop holds the cape up: it fell {held} m, not {fell} m"
    );
    assert!(
        kept > nearest + 0.01,
        "and off the body: {kept} m, not {nearest} m"
    );
}
