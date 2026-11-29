//! M8 8.10c: painting a garment's maps and seeing its constraints. On the caped mannequin
//! (`concordia_tests::caped`): `cloth.vertices` reports where the simulation vertices are,
//! `cloth.paint` paints a map around world points (one undoable edit; a transaction groups a
//! stroke), `cloth.brush` finds the garment under a ray and tints it by a map in the
//! `garment_paint` layer, and four play-world layers draw the simulation mesh, tethers,
//! max-distance spheres and body proxies.

use base64::Engine as _;
use concordia_api::{ApiErrorKind, DebugGeometry, WorldSel};
use concordia_core::math::Vec3;
use concordia_testkit::device_required;
use concordia_tests::caped::{ACTOR, Caped, FREE, GARMENT};
use serde_json::{Value, json};

const CPU: &str = "[cloth]\nbackend = \"cpu\"\n";
/// What the tests fill the cape with before painting (m).
const LOOSE: f32 = 0.25;

fn vec3(v: &Value) -> Vec3 {
    Vec3::new(
        v[0].as_f64().unwrap() as f32,
        v[1].as_f64().unwrap() as f32,
        v[2].as_f64().unwrap() as f32,
    )
}

fn points(v: &Value) -> Vec<Vec3> {
    v.as_array().unwrap().iter().map(vec3).collect()
}

fn floats(v: &Value) -> Vec<f32> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap() as f32)
        .collect()
}

/// `cloth.vertices` of the cape in `world`, with its max distance map.
fn vertices(rig: &mut Caped, world: &str) -> Value {
    let cape = rig.cape.clone();
    rig.ok(
        "cloth.vertices",
        json!({"entity": cape, "world": world, "map": "max_distance"}),
    )
}

/// Every cape vertex free to `LOOSE`.
fn loosen(rig: &mut Caped) {
    rig.ok(
        "cloth.set_map",
        json!({"path": concordia_tests::caped::GARMENT, "map": "max_distance",
               "value": {"Uniform": LOOSE}, "actor": ACTOR}),
    );
}

/// The cape's middle, in the world (the simulation vertex nearest its positions' mean).
fn middle(rig: &mut Caped) -> Vec3 {
    let at = points(&vertices(rig, "edit")["positions"]);
    let mean = at.iter().sum::<Vec3>() / at.len() as f32;
    *at.iter()
        .min_by(|a, b| a.distance(mean).total_cmp(&b.distance(mean)))
        .unwrap()
}

fn paint(rig: &mut Caped, at: Vec3, extra: Value) -> Value {
    let cape = rig.cape.clone();
    let mut params = json!({"entity": cape, "map": "max_distance", "at": [at.to_array()],
                            "mode": "Paint", "value": 0.0, "radius": 0.15,
                            "falloff": "Constant", "actor": ACTOR});
    for (k, v) in extra.as_object().unwrap() {
        params[k] = v.clone();
    }
    rig.ok("cloth.paint", params)
}

#[test]
fn cloth_paint_vertices_report_where_the_simulation_vertices_are() {
    let mut rig = Caped::new(CPU);
    let out = vertices(&mut rig, "edit");
    assert_eq!(out["garment"], concordia_tests::caped::GARMENT);
    let (at, skinned) = (points(&out["positions"]), points(&out["skinned"]));
    assert_eq!(at.len(), rig.sim.positions.len());
    assert_eq!(
        out["indices"].as_array().unwrap().len(),
        rig.sim.indices.len()
    );
    for (v, p) in at.iter().enumerate() {
        let bind = rig
            .to_world
            .transform_point3(Vec3::from_array(rig.sim.positions[v]));
        assert!(p.distance(bind) < 1e-3, "vertex {v}: {p} is not {bind}");
        assert_eq!(*p, skinned[v], "in the edit world they are skinned");
    }
    let values = floats(&out["values"]);
    for (v, &d) in values.iter().enumerate() {
        let want = if rig.anchors.contains(&v) { 0.0 } else { FREE };
        assert_eq!(d, want, "vertex {v}");
    }
    // In play the free vertices fall away from their skinned places; the anchors don't.
    rig.ok("sim.step", json!({"ticks": 30}));
    let out = vertices(&mut rig, "play");
    let (at, skinned) = (points(&out["positions"]), points(&out["skinned"]));
    let moved = (0..at.len())
        .map(|v| at[v].distance(skinned[v]))
        .fold(0.0, f32::max);
    assert!(moved > 0.01, "the cloth moved ({moved} m)");
    for &v in &rig.anchors {
        assert!(at[v].distance(skinned[v]) < 1e-4, "anchor {v}");
    }
}

#[test]
fn cloth_paint_paints_a_region_in_one_undoable_edit() {
    let mut rig = Caped::new(CPU);
    loosen(&mut rig);
    let centre = middle(&mut rig);
    let out = paint(&mut rig, centre, json!({}));
    assert!(out["changed"].as_u64().unwrap() > 0, "{out}");
    let got = vertices(&mut rig, "edit");
    let (at, values) = (points(&got["positions"]), floats(&got["values"]));
    let inside = at.iter().filter(|p| p.distance(centre) <= 0.15).count();
    assert!(inside > 1, "the brush covers several vertices");
    for (v, p) in at.iter().enumerate() {
        let want = if p.distance(centre) <= 0.15 {
            0.0
        } else {
            LOOSE
        };
        assert_eq!(values[v], want, "vertex {v} at {p}");
    }
    assert_eq!(out["anchors"].as_u64().unwrap() as usize, inside);
    rig.ok("txn.undo", json!({"actor": ACTOR}));
    let values = floats(&vertices(&mut rig, "edit")["values"]);
    assert!(values.iter().all(|&v| v == LOOSE), "undone: {values:?}");
    // A stroke is many dabs in one transaction: one undo takes it all back.
    let txn = rig.ok(
        "txn.begin",
        json!({"label": "paint stroke", "actor": ACTOR}),
    )["txn"]
        .clone();
    // The second dab is on a cape vertex about 35 cm from the first (the cape is slanted).
    let second = *at
        .iter()
        .min_by(|a, b| {
            let off = |p: &Vec3| (p.distance(centre) - 0.35).abs();
            off(a).total_cmp(&off(b))
        })
        .unwrap();
    paint(&mut rig, centre, json!({}));
    paint(&mut rig, second, json!({}));
    rig.ok("txn.commit", json!({"txn": txn, "actor": ACTOR}));
    let painted = floats(&vertices(&mut rig, "edit")["values"]);
    assert!(painted.iter().filter(|&&v| v == 0.0).count() > inside);
    rig.ok("txn.undo", json!({"actor": ACTOR}));
    let values = floats(&vertices(&mut rig, "edit")["values"]);
    assert!(values.iter().all(|&v| v == LOOSE), "one undo per stroke");
}

#[test]
fn cloth_paint_mirrors_across_the_wearers_sides() {
    let mut rig = Caped::new(CPU);
    loosen(&mut rig);
    let centre = middle(&mut rig);
    let side = centre + Vec3::new(0.18, 0.0, 0.0);
    paint(&mut rig, side, json!({"radius": 0.06, "mirror": true}));
    let got = vertices(&mut rig, "edit");
    let (at, values) = (points(&got["positions"]), floats(&got["values"]));
    let other = Vec3::new(2.0 * centre.x - side.x, side.y, side.z);
    let near = |q: Vec3| {
        (0..at.len())
            .filter(|&v| at[v].distance(q) <= 0.06)
            .collect::<Vec<_>>()
    };
    assert!(!near(other).is_empty(), "vertices on the other side");
    for v in near(side).into_iter().chain(near(other)) {
        assert_eq!(values[v], 0.0, "vertex {v} at {}", at[v]);
    }
}

#[test]
fn cloth_paint_refuses_bad_strokes() {
    let mut rig = Caped::new(CPU);
    let centre = middle(&mut rig);
    let body = rig.body.clone();
    let cases = [
        (json!({"map": "colour"}), "/map"),
        (json!({"radius": 0.0}), "/radius"),
        (json!({"entity": body}), "/entity"),
        (json!({"map": "mass", "value": 0.0}), "/value"),
        (json!({"value": null}), "/value"),
    ];
    for (extra, at) in cases {
        let cape = rig.cape.clone();
        let mut params = json!({"entity": cape, "map": "max_distance", "at": [centre.to_array()],
                                "value": 0.0, "radius": 0.15, "actor": ACTOR});
        for (k, v) in extra.as_object().unwrap() {
            params[k] = v.clone();
        }
        let e = rig.engine.call(rig.session, "cloth.paint", params.clone());
        let e = e.expect_err(&format!("{params}"));
        assert_eq!(e.kind, ApiErrorKind::InvalidParams, "{params}: {e:?}");
        assert_eq!(e.data.pointer.as_deref(), Some(at), "{params}: {e:?}");
    }
}

#[test]
fn cloth_paint_the_painted_region_stays_skinned_in_play() {
    let mut rig = Caped::new(CPU);
    loosen(&mut rig);
    let centre = middle(&mut rig);
    paint(&mut rig, centre, json!({}));
    let painted: Vec<usize> = floats(&vertices(&mut rig, "edit")["values"])
        .iter()
        .enumerate()
        .filter(|(_, v)| **v == 0.0)
        .map(|(i, _)| i)
        .collect();
    rig.ok("sim.step", json!({"ticks": 120}));
    let out = vertices(&mut rig, "play");
    let (at, skinned) = (points(&out["positions"]), points(&out["skinned"]));
    for &v in &painted {
        assert!(
            at[v].distance(skinned[v]) < 1e-4,
            "painted vertex {v} follows the skin"
        );
    }
    let free = (0..at.len())
        .filter(|v| !painted.contains(v))
        .map(|v| at[v].distance(skinned[v]))
        .fold(0.0, f32::max);
    assert!(free > 0.01, "the rest is cloth ({free} m)");
}

/// The cape's `garment_paint` layer in the edit world.
fn tint(rig: &Caped) -> Option<DebugGeometry> {
    rig.engine.debug_geometry("garment_paint", WorldSel::edit)
}

#[test]
fn cloth_paint_brush_finds_the_garment_and_tints_it_by_its_map() {
    let mut rig = Caped::new(CPU);
    assert!(rig.engine.debug_layers().contains(&"garment_paint"));
    assert!(tint(&rig).is_none(), "nothing to draw before a brush");
    let centre = middle(&mut rig);
    let cape = rig.cape.clone();
    // The mannequin faces +z and the cape hangs on its back: look at it from behind.
    let out = rig.ok(
        "cloth.brush",
        json!({"entity": cape, "map": "max_distance", "radius": 0.15,
               "origin": (centre - Vec3::Z * 2.0).to_array(), "direction": [0.0, 0.0, 1.0]}),
    );
    let hit = vec3(&out["hit"]);
    assert!(
        hit.distance(centre) < 0.02,
        "{hit} is the cape's middle {centre}"
    );
    let legend = &out["legend"];
    assert_eq!(
        (legend["low"].as_f64(), legend["high"].as_f64()),
        (Some(0.0), Some(0.25)),
        "{legend}"
    );
    assert_eq!(
        (&legend["unit"], &legend["low_label"], &legend["high_label"]),
        (&json!("m"), &json!("skinned"), &json!("free"))
    );
    let g = tint(&rig).expect("the tint and the ring");
    assert_eq!(g.triangles.len(), rig.sim.indices.len() / 3);
    let ring: Vec<_> = g.lines.iter().map(|l| l.from).collect();
    assert!(!ring.is_empty());
    for p in &ring {
        assert!(
            (p.distance(hit) - 0.15).abs() < 0.01,
            "the ring is the brush's radius around the hit: {p}"
        );
    }
    // Anchors tint as the legend's low end, free vertices as its high end.
    let anchored = |t: &[u32]| t.iter().all(|v| rig.anchors.contains(&(*v as usize)));
    let faces = rig.sim.indices.chunks(3).collect::<Vec<_>>();
    let low = faces
        .iter()
        .position(|t| anchored(t))
        .expect("an anchored face");
    let high = faces
        .iter()
        .position(|t| t.iter().all(|v| !rig.anchors.contains(&(*v as usize))))
        .expect("a free face");
    assert_ne!(g.triangles[low].color, g.triangles[high].color);
    // A miss shows the tint without a ring; no entity turns it off.
    let cape = rig.cape.clone();
    let out = rig.ok(
        "cloth.brush",
        json!({"entity": cape, "map": "max_distance", "radius": 0.15,
               "origin": [0.0, 50.0, 0.0], "direction": [0.0, 1.0, 0.0]}),
    );
    assert!(out["hit"].is_null(), "{out}");
    let g = tint(&rig).unwrap();
    assert!(g.lines.is_empty() && !g.triangles.is_empty());
    rig.ok("cloth.brush", json!({}));
    assert!(tint(&rig).is_none());
}

#[test]
fn cloth_paint_brush_tint_follows_painting() {
    let mut rig = Caped::new(CPU);
    loosen(&mut rig);
    let centre = middle(&mut rig);
    let cape = rig.cape.clone();
    rig.ok(
        "cloth.brush",
        json!({"entity": cape, "map": "max_distance", "radius": 0.15}),
    );
    let before = tint(&rig).unwrap();
    paint(&mut rig, centre, json!({}));
    let after = tint(&rig).unwrap();
    let changed = before
        .triangles
        .iter()
        .zip(&after.triangles)
        .filter(|(a, b)| a.color != b.color)
        .count();
    assert!(changed > 0, "painting retints the garment");
}

/// The layer `name` of the play world, after a few ticks.
fn play_layer(rig: &Caped, name: &str) -> DebugGeometry {
    rig.engine
        .debug_geometry(name, WorldSel::play)
        .unwrap_or_else(|| panic!("{name} is drawn in play"))
}

#[test]
fn cloth_paint_constraint_layers_draw_the_garment_in_play() {
    let mut rig = Caped::new(CPU);
    for layer in [
        "cloth_mesh",
        "cloth_tethers",
        "cloth_max_distance",
        "cloth_proxies",
    ] {
        assert!(rig.engine.debug_layers().contains(&layer), "{layer}");
    }
    rig.ok("sim.step", json!({"ticks": 10}));
    let out = vertices(&mut rig, "play");
    let (at, skinned) = (points(&out["positions"]), points(&out["skinned"]));
    // The simulation mesh: each edge once, between simulated positions.
    let mut edges = std::collections::BTreeSet::new();
    for t in rig.sim.indices.chunks(3) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            edges.insert((a.min(b), a.max(b)));
        }
    }
    let mesh = play_layer(&rig, "cloth_mesh");
    assert_eq!(mesh.lines.len(), edges.len());
    let on_vertex = |p: Vec3| at.iter().any(|q| q.distance(p) < 1e-5);
    assert!(
        mesh.lines
            .iter()
            .all(|l| on_vertex(l.from) && on_vertex(l.to))
    );
    // A tether per free vertex, to an anchor.
    let free = at.len() - rig.anchors.len();
    let tethers = play_layer(&rig, "cloth_tethers");
    assert_eq!(tethers.lines.len(), free);
    let anchor_at = |p: Vec3| rig.anchors.iter().any(|&a| at[a].distance(p) < 1e-5);
    assert!(tethers.lines.iter().all(|l| anchor_at(l.to)));
    // A max-distance circle around each free vertex's skinned place, of its max distance.
    let spheres = play_layer(&rig, "cloth_max_distance");
    assert!(spheres.lines.len() >= free);
    let around_skin = |p: Vec3| skinned.iter().any(|s| (s.distance(p) - FREE).abs() < 1e-3);
    assert!(spheres.lines.iter().all(|l| around_skin(l.from)));
    // The body proxies, around the body.
    let proxies = play_layer(&rig, "cloth_proxies");
    assert!(!proxies.lines.is_empty());
    let body = concordia_scene::builtin::world_transform(rig.play(), Caped::id(&rig.body))
        .unwrap()
        .transform_point3(Vec3::ZERO);
    assert!(
        proxies.lines.iter().all(|l| l.from.distance(body) < 2.0),
        "on the mannequin"
    );
    // The edit world has no constraints to show.
    assert!(
        rig.engine
            .debug_geometry("cloth_tethers", WorldSel::edit)
            .is_none()
    );
}

#[test]
fn cloth_paint_backstop_layer_draws_each_sphere_behind_the_skin() {
    let mut rig = Caped::new(CPU);
    assert!(rig.engine.debug_layers().contains(&"cloth_backstop"));
    rig.ok("sim.step", json!({"ticks": 1}));
    let unpainted = rig.engine.debug_geometry("cloth_backstop", WorldSel::play);
    assert!(
        unpainted.is_none_or(|g| g.lines.is_empty()),
        "no backstop, no spheres"
    );
    let (behind, radius) = (0.01, 0.05);
    let mut rig = Caped::new(CPU);
    for (map, value) in [("backstop_distance", behind), ("backstop_radius", radius)] {
        rig.ok(
            "cloth.set_map",
            json!({"path": GARMENT, "map": map, "value": {"Uniform": value}, "actor": ACTOR}),
        );
    }
    rig.ok("sim.step", json!({"ticks": 10}));
    let out = vertices(&mut rig, "play");
    let skinned = points(&out["skinned"]);
    let positions: Vec<[f32; 3]> = skinned.iter().map(|p| p.to_array()).collect();
    let normals = concordia_assets::vertex_normals(&positions, &rig.sim.indices);
    let centres: Vec<Vec3> = (0..skinned.len())
        .filter(|v| !rig.anchors.contains(v))
        .map(|v| skinned[v] - Vec3::from_array(normals[v]).normalize() * (behind + radius))
        .collect();
    let spheres = play_layer(&rig, "cloth_backstop");
    assert!(
        spheres.lines.len() >= 2 * centres.len(),
        "two circles per free vertex"
    );
    let on_a_sphere = |p: Vec3| {
        centres
            .iter()
            .any(|c| (c.distance(p) - radius).abs() < 1e-3)
    };
    assert!(
        spheres
            .lines
            .iter()
            .all(|l| on_a_sphere(l.from) && on_a_sphere(l.to)),
        "every circle lies on its vertex's backstop sphere"
    );
}

#[test]
fn cloth_paint_tint_draws_in_a_capture() {
    let mut rig = Caped::new(&format!("{CPU}\n[render]\n"));
    let centre = middle(&mut rig);
    let cape = rig.cape.clone();
    rig.ok(
        "cloth.brush",
        json!({"entity": cape, "map": "max_distance", "radius": 0.15,
               "origin": (centre - Vec3::Z * 2.0).to_array(), "direction": [0.0, 0.0, 1.0]}),
    );
    let view = json!({"eye": (centre - Vec3::Z * 1.2).to_array(), "target": centre.to_array(),
                      "projection": {"Perspective": {"fov_y": 0.9, "near": 0.05, "far": 100.0}}});
    let shot = |rig: &mut Caped, debug: Value| -> Option<Vec<u8>> {
        let out = rig.engine.call(
            rig.session,
            "capture.screenshot",
            json!({"width": 160, "height": 120, "view": view, "debug": debug}),
        );
        match out {
            Ok(v) => {
                let png = base64::engine::general_purpose::STANDARD
                    .decode(v["image"]["data_base64"].as_str().unwrap())
                    .unwrap();
                Some(png)
            }
            Err(e) if e.kind == ApiErrorKind::GpuUnavailable && !device_required(backend()) => None,
            Err(e) => panic!("{e:?}"),
        }
    };
    let Some(plain) = shot(&mut rig, json!([])) else {
        return;
    };
    let tinted = shot(&mut rig, json!(["garment_paint"])).unwrap();
    let decode = |png: &[u8]| {
        concordia_testkit::golden::RgbaImage::from_png(png)
            .unwrap()
            .pixels()
            .to_vec()
    };
    let (a, b) = (decode(&plain), decode(&tinted));
    let changed = a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count();
    assert!(
        changed > 2000,
        "the tint covers the cape ({changed} pixels)"
    );
}

fn backend() -> concordia_rhi::Backend {
    concordia_rhi_select::choose_from_env(Default::default()).expect("a valid CONCORDIA_BACKEND")
}
