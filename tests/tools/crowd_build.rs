//! Builds M7's crowd project (`examples/m7-crowd`, phase 7.9) through the Engine API as
//! `tool:crowd-builder`: a 490 m square with pillars, a sun and a camera (`square`), the same with
//! a spawner of 100,000 walkers (`crowd`), the walkers' two meshes and their template.
//!
//! Our own work (CC0-1.0). `just crowd-build` (from the repository root).

use std::path::Path;

use concordia_core::math::Vec3;
use concordia_tests::scene_build::{Lens, Result, SceneBuilder, Slab};
use serde_json::json;

const ACTOR: &str = "tool:crowd-builder";

/// Half the square's side, in meters: 100,000 walkers 1.5 m apart are 474 m wide.
const HALF: f32 = 245.0;
/// Where the camera and the simulation LOD's viewer are.
const EYE: Vec3 = Vec3::new(0.0, 9.0, 150.0);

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
    square(&mut b)?;
    b.save()?;
    b.fresh("scenes/crowd.scene.ron", "Crowd")?;
    square(&mut b)?;
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Walkers",
            "Transform": at(Vec3::ZERO),
            "Spawner": {"template": "walker", "count": 100_000, "seed": 7,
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

/// The paving and its navmesh, sixteen pillars, the sun, the camera and the LOD's viewer.
fn square(b: &mut SceneBuilder) -> Result<()> {
    let paving = b.material("paving");
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Paving",
            "Transform": {"translation": [0.0, -0.5, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0],
                          "scale": [2.0 * HALF, 1.0, 2.0 * HALF]},
            "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": paving, "cast_shadows": true},
            "RigidBody": {"kind": "Static"},
            "Collider": {"shape": {"Box": {"half_extents": [HALF, 0.5, HALF]}}},
        }, "actor": ACTOR}),
    )?;
    let stone = b.material("stone");
    for i in 0..16 {
        let (x, z) = (
            (i % 4) as f32 * 100.0 - 150.0,
            (i / 4) as f32 * 100.0 - 150.0,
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
            "NavMeshVolume": {"half_extents": [HALF, 3.0, HALF], "agent_radius": 0.25, "tile_size": 128},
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
        json!({"components": {"Name": "Viewer", "Transform": at(EYE), "LodViewer": null}, "actor": ACTOR}),
    )?;
    b.camera(
        EYE,
        Vec3::new(0.0, 0.0, 90.0),
        Lens {
            exposure_ev100: 13.0,
            fov_y: 0.87,
            far: 1000.0,
        },
    )
}
