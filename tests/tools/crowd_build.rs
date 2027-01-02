//! Builds M7's crowd project (`examples/m7-crowd`, phase 7.9) through the Engine API as
//! `tool:crowd-builder`: a 490 m square with pillars, a sun and a camera (`square`), the same with
//! a spawner of 100,000 walkers (`crowd`), a smaller one of 10,000 (`crowd_10k`), the walkers' two meshes and their template; and a
//! smaller square of 5,000 animated strollers (`strollers`), skinned near the camera.
//!
//! Our own work (CC0-1.0). `just crowd-build` (from the repository root).

use std::path::Path;

use concordia_core::math::Vec3;
use concordia_tests::scene_build::{Lens, Result, SceneBuilder, Slab};
use serde_json::json;

const ACTOR: &str = "tool:crowd-builder";

/// A square and who looks at it.
struct Square {
    /// Half its side, in meters.
    half: f32,
    /// Meters between its sixteen pillars.
    pillars: f32,
    /// Where the camera and the simulation LOD's viewer are.
    eye: Vec3,
    /// What the camera looks at.
    target: Vec3,
}

/// 100,000 walkers 1.5 m apart are 474 m wide.
const WIDE: Square = Square {
    half: 245.0,
    pillars: 100.0,
    eye: Vec3::new(0.0, 9.0, 150.0),
    target: Vec3::new(0.0, 0.0, 90.0),
};
/// 10,000 walkers 1.5 m apart are 150 m wide.
const MIDDLE: Square = Square {
    half: 80.0,
    pillars: 33.0,
    eye: Vec3::new(0.0, 9.0, 60.0),
    target: Vec3::new(0.0, 0.0, 0.0),
};
/// 5,000 strollers 1.5 m apart are 106 m wide; the camera stands at the edge, just above heads.
const SMALL: Square = Square {
    half: 60.0,
    pillars: 26.0,
    eye: Vec3::new(0.0, 3.2, 55.0),
    target: Vec3::new(0.0, 0.6, 38.0),
};

/// The strollers' coats: one kind of stroller each, so they don't all step together.
const COATS: [[f32; 3]; 5] = [
    [0.16, 0.22, 0.36],
    [0.42, 0.14, 0.1],
    [0.2, 0.3, 0.16],
    [0.5, 0.4, 0.22],
    [0.3, 0.28, 0.27],
];
/// Strollers of each kind.
const EACH: u32 = 1000;
/// A kind's strollers are this far apart; the kinds fill each other's gaps to 1.5 m.
const APART: f32 = 3.35;
/// Strollers nearer than this are skinned, in meters: about 430 of them, half in view.
const SKINNED: f32 = 25.0;
/// The mannequin's walk covers this much ground a second, and lasts this long.
const STRIDE: f32 = 0.9;
const WALK_SECONDS: f32 = 1.6;

const SURFACES: [(&str, [f32; 3], f32); 3] = [
    ("paving", [0.42, 0.4, 0.37], 0.85),
    ("stone", [0.6, 0.57, 0.5], 0.8),
    ("coat", [0.16, 0.22, 0.36], 0.9),
];

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let project = root.join("examples/m7-crowd");
    let mut b = SceneBuilder::open(&project, ACTOR, "crowd-build")?;
    for (name, [r, g, bl], roughness) in SURFACES {
        let slab = Slab {
            color: [r, g, bl, 1.0],
            roughness,
            ..Slab::default()
        };
        b.write_material(name, "Opaque", false, &slab)?;
    }
    walker(&mut b, &project)?;
    b.fresh("scenes/square.scene.ron", "Square")?;
    square(&mut b, &WIDE)?;
    b.save()?;
    strollers(&mut b, &root)?;
    walkers(&mut b, ("crowd_10k", "Crowd of 10,000"), &MIDDLE, 10_000)?;
    walkers(&mut b, ("crowd", "Crowd"), &WIDE, 100_000)
}

/// The scene `file`, called `name`: `count` walkers on the square `s`.
fn walkers(b: &mut SceneBuilder, (file, name): (&str, &str), s: &Square, count: u32) -> Result<()> {
    b.fresh(&format!("scenes/{file}.scene.ron"), name)?;
    square(b, s)?;
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Walkers",
            "Transform": at(Vec3::ZERO),
            "Spawner": {"template": "walker", "count": count, "seed": 7,
                        "distribution": {"Grid": {"spacing": 1.5}}},
        }, "actor": ACTOR}),
    )?;
    b.save()
}

fn at(p: Vec3) -> serde_json::Value {
    json!({"translation": p.to_array(), "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]})
}

/// The walker's meshes, a figure of revolution with its feet at the origin and a five-sided one
/// for far away, and its template.
fn walker(b: &mut SceneBuilder, project: &Path) -> Result<()> {
    let near = b.generate(
        "assets/walker.glb",
        json!({"Lathe": {"segments": 14, "profile": [
            [0.0, 0.0], [0.13, 0.0], [0.16, 0.45], [0.19, 0.9], [0.23, 1.3], [0.2, 1.42],
            [0.07, 1.48], [0.07, 1.53], [0.12, 1.6], [0.13, 1.69], [0.09, 1.78], [0.0, 1.81]]}}),
        1,
    )?;
    let far = b.generate(
        "assets/walker_far.glb",
        json!({"Lathe": {"segments": 5, "profile": [
            [0.0, 0.0], [0.15, 0.0], [0.23, 1.3], [0.1, 1.5], [0.12, 1.7], [0.0, 1.81]]}}),
        1,
    )?;
    let coat = b.material("coat");
    let template = format!(
        r#"// Written by `just crowd-build`.
Template(
    format: 1,
    description: "A walker in the crowd: 100 neighbours share one mind.",
    traits: {{
        "Crowd": (
            agent: (max_speed: 1.5, radius: 0.25, height: 1.8, target_desired_distance: 0.5),
            crowd: (),
            mind: Some((template: "mind", group_size: 100)),
        ),
    }},
    components: {{
        "Name": "Walker",
        "MeshRenderer": (mesh: "{near}", material: "{coat}", cast_shadows: true, mobility: Movable),
        "Representation": (
            instanced: Some((mesh: "{far}", material: "{coat}", cast_shadows: true, mobility: Movable)),
            instanced_from: 30.0,
            hidden_from: 1000.0,
        ),
        "LodProfile": (distances: (20.0, 60.0, 120.0), rates: (2, 4, 8), hysteresis: 2.0),
    }},
)
"#
    );
    std::fs::write(project.join("templates/walker.template.ron"), template)?;
    Ok(())
}

/// The `strollers` scene: five kinds of `m12-rig`'s mannequin that differ in coat and in where
/// their walk starts, each with a graph that blends standing into walking by how fast it moves.
fn strollers(b: &mut SceneBuilder, root: &Path) -> Result<()> {
    let project = root.join("examples/m7-crowd");
    std::fs::copy(
        root.join("examples/m12-rig/assets/characters/mannequin.glb"),
        project.join("assets/mannequin.glb"),
    )?;
    let body = b.import("assets/mannequin.glb")?;
    let far = b.import("assets/walker_far.glb")?;
    std::fs::create_dir_all(project.join("anim"))?;
    b.fresh("scenes/strollers.scene.ron", "Strollers")?;
    square(b, &SMALL)?;
    for (i, [r, g, bl]) in COATS.into_iter().enumerate() {
        let coat = b.write_material(
            &format!("coat_{i}"),
            "Opaque",
            false,
            &Slab {
                color: [r, g, bl, 1.0],
                roughness: 0.85,
                ..Slab::default()
            },
        )?;
        let path = format!("anim/stroll_{i}.animgraph.ron");
        let start = i as f32 / COATS.len() as f32 * WALK_SECONDS;
        std::fs::write(project.join(&path), stroll_graph(&body, start))?;
        let graph = b.import(&path)?;
        let template = stroller_template(&body, &far, &coat, &graph);
        std::fs::write(
            project.join(format!("templates/stroller_{i}.template.ron")),
            template,
        )?;
        let offset = Vec3::new((i % 3) as f32 * 1.1, 0.0, (i / 3) as f32 * 1.6);
        b.call(
            "entity.spawn",
            json!({"components": {
                "Name": format!("Strollers {i}"),
                "Transform": at(offset),
                "Spawner": {"template": format!("stroller_{i}"), "count": EACH, "seed": 7 + i,
                            "distribution": {"Grid": {"spacing": APART}}},
            }, "actor": ACTOR}),
        )?;
    }
    b.save()
}

/// Standing blended into the walk by `walk_amount`, the walk starting `start` seconds in.
fn stroll_graph(body: &str, start: f32) -> String {
    format!(
        r#"// Written by `just crowd-build`.
AnimGraph(
    version: 2,
    parameters: {{"walk_amount": Float(0.0)}},
    nodes: {{
        "idle": Clip(clip: "{body}#clip/idle", looping: true),
        "walk": Clip(clip: "{body}#clip/walk", looping: true, start_position: {start:?}),
        "stroll": Blend2(a: "idle", b: "walk", amount: "walk_amount"),
    }},
    root: "stroll",
)
"#
    )
}

/// A stroller: skinned and animated near the camera, a five-sided figure far away.
fn stroller_template(body: &str, far: &str, coat: &str, graph: &str) -> String {
    format!(
        r#"// Written by `just crowd-build`.
Template(
    format: 1,
    description: "An animated stroller: 10 neighbours share one mind.",
    traits: {{
        "Crowd": (
            agent: (max_speed: {STRIDE:?}, radius: 0.25, height: 1.8, target_desired_distance: 0.5),
            crowd: (),
            mind: Some((template: "mind", group_size: 10)),
        ),
    }},
    components: {{
        "Name": "Stroller",
        "MeshRenderer": (mesh: "{body}#mesh/mesh/0", material: "{coat}", cast_shadows: true, mobility: Movable),
        "Skinned": (skin: "{body}#skin/0"),
        "AnimGraphPlayer": (graph: "{graph}"),
        "MoveSpeed": (parameter: "walk_amount", full: {STRIDE:?}),
        "Representation": (
            instanced: Some((mesh: "{far}#mesh/mesh/0", material: "{coat}", cast_shadows: true, mobility: Movable)),
            instanced_from: {SKINNED:?},
            hidden_from: 1000.0,
        ),
        "LodProfile": (distances: ({SKINNED:?}, 50.0, 90.0), rates: (2, 4, 8), hysteresis: 2.0),
    }},
)
"#
    )
}

/// The paving and its navmesh, sixteen pillars, the sun, the camera and the LOD's viewer.
fn square(b: &mut SceneBuilder, s: &Square) -> Result<()> {
    let half = s.half;
    let paving = b.material("paving");
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Paving",
            "Transform": {"translation": [0.0, -0.5, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0],
                          "scale": [2.0 * half, 1.0, 2.0 * half]},
            "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": paving, "cast_shadows": true},
            "RigidBody": {"kind": "Static"},
            "Collider": {"shape": {"Box": {"half_extents": [half, 0.5, half]}}},
        }, "actor": ACTOR}),
    )?;
    let stone = b.material("stone");
    for i in 0..16 {
        let (x, z) = (
            ((i % 4) as f32 - 1.5) * s.pillars,
            ((i / 4) as f32 - 1.5) * s.pillars,
        );
        b.call(
            "entity.spawn",
            json!({"components": {
                "Name": format!("Pillar {}", i + 1),
                "Transform": {"translation": [x, 5.0, z], "rotation": [0.0, 0.0, 0.0, 1.0],
                              "scale": [3.0, 10.0, 3.0]},
                "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": stone, "cast_shadows": true},
                "RigidBody": {"kind": "Static"},
                "Collider": {"shape": {"Box": {"half_extents": [1.5, 5.0, 1.5]}}},
            }, "actor": ACTOR}),
        )?;
    }
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Navmesh",
            "Transform": at(Vec3::ZERO),
            "NavMeshVolume": {"half_extents": [half, 3.0, half], "agent_radius": 0.25, "tile_size": 128},
        }, "actor": ACTOR}),
    )?;
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Sun",
            "Transform": {"translation": [0.0, 50.0, 0.0], "rotation": [-0.38268343, 0.0, 0.0, 0.9238795],
                          "scale": [1.0, 1.0, 1.0]},
            "DirectionalLight": {"color": [1.0, 0.96, 0.9], "illuminance_lux": 40000.0, "shadows": {}},
        }, "actor": ACTOR}),
    )?;
    b.call(
        "entity.spawn",
        json!({"components": {"Name": "Viewer", "Transform": at(s.eye), "LodViewer": null}, "actor": ACTOR}),
    )?;
    b.camera(
        s.eye,
        s.target,
        Lens {
            exposure_ev100: 13.0,
            fov_y: 0.87,
            far: 1000.0,
        },
    )
}
