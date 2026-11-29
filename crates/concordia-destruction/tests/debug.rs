//! Destruction's debug layers (M8 8.10c): the fracture preview with its explode factor, bonds
//! coloured by strength, cluster levels, the strain heat map in play, and fields drawn as gizmos.
//! The rig's slab is a 2 × 1 × 1 m box 3 m up.

mod rig;

use concordia_api::{ApiErrorKind, DebugGeometry, DebugLine, WorldSel};
use concordia_core::math::Vec3;
use concordia_destruction::{strain_color, strength_color};
use rig::{ACTOR, RECIPE, Rig};
use serde_json::{Value, json};

/// The rig's slab, recut into `count` slices along x with `structure`.
fn slices(rig: &mut Rig, count: u32, structure: Value) -> Value {
    let slab = rig.scene();
    let recipe = rig.ok("fracture.inspect", json!({"path": RECIPE}))["recipe"].clone();
    rig.ok(
        "fracture.generate",
        json!({"mesh": recipe["source"], "pattern": {"Slices": {"normal": [1.0, 0.0, 0.0], "count": count}},
               "path": RECIPE, "actor": ACTOR, "structure": structure}),
    );
    slab
}

fn structure(levels: Value, edges: Value) -> Value {
    json!({"density": 1000.0, "strength": 0.001, "levels": levels, "edges": edges})
}

fn layer(rig: &Rig, name: &str, world: WorldSel) -> Option<DebugGeometry> {
    rig.engine.debug_geometry(name, world)
}

fn x_range(g: &DebugGeometry) -> (f32, f32) {
    g.triangles
        .iter()
        .flat_map(|t| t.points)
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.x), hi.max(p.x))
        })
}

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-3
}

#[test]
fn the_explode_preview_pushes_pieces_apart_from_their_centre() {
    let mut rig = Rig::new();
    rig.scene();
    for name in [
        "fracture_pieces",
        "fracture_bonds",
        "fracture_clusters",
        "destruction_strain",
        "fields",
    ] {
        assert!(rig.engine.debug_layers().contains(&name), "{name}");
    }
    assert!(
        layer(&rig, "fracture_pieces", WorldSel::edit).is_none(),
        "nothing before a preview"
    );
    let out = rig.ok("destruction.preview", json!({"explode": 0.0}));
    assert_eq!(
        (out["breakables"].clone(), out["pieces"].clone()),
        (json!(1), json!(2))
    );
    let whole = layer(&rig, "fracture_pieces", WorldSel::edit).expect("the pieces");
    let (lo, hi) = x_range(&whole);
    assert!(
        (lo + 1.0).abs() < 1e-3 && (hi - 1.0).abs() < 1e-3,
        "{lo} {hi}"
    );
    let colours: std::collections::BTreeSet<_> = whole
        .triangles
        .iter()
        .map(|t| t.color.map(f32::to_bits))
        .collect();
    assert!(colours.len() > 1, "each piece has its own colour");
    // Each half's centre is 0.5 m from the slab's: explode 1 moves each 0.5 m further out.
    rig.ok("destruction.preview", json!({"explode": 1.0}));
    let apart = layer(&rig, "fracture_pieces", WorldSel::edit).unwrap();
    assert_eq!(apart.triangles.len(), whole.triangles.len());
    let (lo, hi) = x_range(&apart);
    assert!(
        (lo + 1.5).abs() < 1e-3 && (hi - 1.5).abs() < 1e-3,
        "{lo} {hi}"
    );
    let e = rig
        .call("destruction.preview", json!({"explode": -1.0}))
        .unwrap_err();
    assert_eq!(e.kind, ApiErrorKind::InvalidParams, "{e:?}");
    assert_eq!(e.data.pointer.as_deref(), Some("/explode"));
}

#[test]
fn bonds_join_piece_centres_coloured_by_strength() {
    let mut rig = Rig::new();
    slices(
        &mut rig,
        3,
        structure(json!([]), json!([{"a": 0, "b": 1, "strength": 10.0}])),
    );
    rig.ok("destruction.preview", json!({"explode": 0.0}));
    let g = layer(&rig, "fracture_bonds", WorldSel::edit).expect("bonds");
    assert_eq!(g.lines.len(), 2, "three slices, two bonds");
    let centre = |x: f32| Vec3::new(x, 3.0, 0.0);
    let third = 2.0 / 3.0;
    let joins = |l: &DebugLine, a: f32, b: f32| near(l.from, centre(a)) && near(l.to, centre(b));
    let strong = g.lines.iter().find(|l| joins(l, -third, 0.0)).expect("0–1");
    let weak = g.lines.iter().find(|l| joins(l, 0.0, third)).expect("1–2");
    assert_eq!(strong.color, strength_color(1.0), "the strongest bond");
    assert_ne!(strong.color, weak.color);
    // Exploded, the bonds follow the pieces.
    rig.ok("destruction.preview", json!({"explode": 1.0}));
    let g = layer(&rig, "fracture_bonds", WorldSel::edit).unwrap();
    assert!(
        g.lines.iter().any(|l| joins(l, -2.0 * third, 0.0)),
        "{:?}",
        g.lines
    );
}

#[test]
fn clusters_link_each_cluster_to_its_members_coloured_by_level() {
    let mut rig = Rig::new();
    let levels = json!([
        {"grouping": {"KMeans": {"clusters": 2}}, "damage_threshold": 1.0},
        {"grouping": {"KMeans": {"clusters": 1}}, "damage_threshold": 1.0}
    ]);
    slices(&mut rig, 4, structure(levels, json!([])));
    rig.ok("destruction.preview", json!({"explode": 0.0}));
    let g = layer(&rig, "fracture_clusters", WorldSel::edit).expect("clusters");
    // Level one: four pieces to two clusters, one bond between them; level two: two to one.
    assert_eq!(g.lines.len(), 4 + 1 + 2, "{:?}", g.lines);
    let colours: std::collections::BTreeSet<_> =
        g.lines.iter().map(|l| l.color.map(f32::to_bits)).collect();
    assert_eq!(colours.len(), 2, "one colour per level");
    // Level one's clusters sit at x = ±0.5, over their two pieces at ±0.25 and ±0.75.
    let left = Vec3::new(-0.5, 3.0, 0.0);
    let spokes = g
        .lines
        .iter()
        .filter(|l| near(l.from, left))
        .map(|l| l.to.x)
        .collect::<Vec<_>>();
    assert!(
        spokes.iter().any(|x| (x + 0.75).abs() < 1e-3)
            && spokes.iter().any(|x| (x + 0.25).abs() < 1e-3),
        "{spokes:?}"
    );
}

#[test]
fn the_strain_heat_map_colours_bonds_by_damage_over_strength() {
    let mut rig = Rig::new();
    rig.scene();
    assert!(layer(&rig, "destruction_strain", WorldSel::edit).is_none());
    rig.ok("sim.step", json!({"ticks": 2}));
    let cold = layer(&rig, "destruction_strain", WorldSel::play).expect("in play");
    assert_eq!(cold.lines.len(), 1);
    assert_eq!(cold.lines[0].color, strain_color(0.0));
    // The slab's one bond is 1 m² at 0.001 per m²: strain it half way.
    let at = (cold.lines[0].from + cold.lines[0].to) * 0.5;
    rig.ok(
        "destruction.apply_strain",
        json!({"center": at.to_array(), "radius": 5.0, "amount": 0.0005}),
    );
    let warm = layer(&rig, "destruction_strain", WorldSel::play).unwrap();
    assert_eq!(warm.lines[0].color, strain_color(0.5));
    assert_ne!(warm.lines[0].color, cold.lines[0].color);
}

#[test]
fn strain_and_strength_colours_run_from_cold_to_hot() {
    let (cold, hot) = (strain_color(0.0), strain_color(1.0));
    assert!(cold[1] > cold[0], "unstrained is green: {cold:?}");
    assert!(hot[0] > hot[1], "about to break is red: {hot:?}");
    assert_eq!(strain_color(2.0), hot, "clamped");
    let reds: Vec<f32> = (0..=10).map(|k| strain_color(k as f32 / 10.0)[0]).collect();
    assert!(reds.windows(2).all(|w| w[1] >= w[0]), "{reds:?}");
    assert_ne!(strength_color(0.0), strength_color(1.0));
}

/// The `fields` layer's line ends' distances from `centre`.
fn radii(g: &DebugGeometry, centre: Vec3) -> Vec<f32> {
    g.lines
        .iter()
        .flat_map(|l| [l.from, l.to])
        .map(|p| p.distance(centre))
        .collect()
}

fn spawn_field(rig: &mut Rig, at: [f32; 3], field: Value) {
    rig.ok(
        "entity.spawn",
        json!({"components": {
            "Transform": {"translation": at, "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Field": field
        }, "actor": ACTOR}),
    );
}

#[test]
fn fields_are_drawn_as_their_shapes_and_falloff() {
    let mut rig = Rig::new();
    rig.ok(
        "scene.new",
        json!({"path": "scenes/f.scene.ron", "name": "F", "actor": ACTOR}),
    );
    assert!(layer(&rig, "fields", WorldSel::edit).is_none());
    spawn_field(
        &mut rig,
        [1.0, 2.0, 3.0],
        json!({"shape": {"Sphere": {"radius": 2.0}}, "falloff": "Linear",
               "effect": "Strain", "magnitude": 1.0, "duration": 0.0}),
    );
    let g = layer(&rig, "fields", WorldSel::edit).expect("the sphere");
    let r = radii(&g, Vec3::new(1.0, 2.0, 3.0));
    // The sphere, and rings where a linear falloff's weight is 3/4, 1/2 and 1/4.
    for want in [2.0, 0.5, 1.0, 1.5] {
        assert!(
            r.iter().any(|d| (d - want).abs() < 1e-3),
            "no ring at {want}: {r:?}"
        );
    }
    assert!(
        r.iter()
            .all(|d| [2.0, 0.5, 1.0, 1.5].iter().any(|w| (d - w).abs() < 1e-3)),
        "{r:?}"
    );
    let strain = g.lines[0].color;
    // A box: its corners.
    let mut rig = Rig::new();
    rig.ok(
        "scene.new",
        json!({"path": "scenes/f.scene.ron", "name": "F", "actor": ACTOR}),
    );
    spawn_field(
        &mut rig,
        [0.0, 0.0, 0.0],
        json!({"shape": {"Box": {"half_extents": [1.0, 2.0, 3.0]}}, "falloff": "None",
               "effect": "Kill", "magnitude": 0.0, "duration": 0.0}),
    );
    let g = layer(&rig, "fields", WorldSel::edit).unwrap();
    assert_eq!(g.lines.len(), 12, "a box's edges");
    let corner = |p: Vec3| p.abs().distance(Vec3::new(1.0, 2.0, 3.0)) < 1e-4;
    assert!(g.lines.iter().all(|l| corner(l.from) && corner(l.to)));
    assert_ne!(g.lines[0].color, strain, "coloured by effect");
    // A plane: lines in it, and its normal.
    let mut rig = Rig::new();
    rig.ok(
        "scene.new",
        json!({"path": "scenes/f.scene.ron", "name": "F", "actor": ACTOR}),
    );
    spawn_field(
        &mut rig,
        [0.0, 1.0, 0.0],
        json!({"shape": {"Plane": {"normal": [0.0, 1.0, 0.0]}}, "falloff": "None",
               "effect": "Force", "magnitude": 1.0, "duration": 0.0}),
    );
    let g = layer(&rig, "fields", WorldSel::edit).unwrap();
    let off_plane: Vec<_> = g
        .lines
        .iter()
        .filter(|l| (l.from.y - 1.0).abs() > 1e-4 || (l.to.y - 1.0).abs() > 1e-4)
        .collect();
    assert_eq!(off_plane.len(), 1, "only the normal leaves the plane");
    assert!(off_plane[0].to.y > 1.0, "it points along the normal");
    // Fields are drawn in play too.
    rig.ok("sim.step", json!({"ticks": 1}));
    assert!(layer(&rig, "fields", WorldSel::play).is_some());
}
