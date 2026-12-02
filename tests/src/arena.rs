//! M4's spell arena (`examples/m4-lighting`, 4.7c): its geometry and its eight shadowed lights,
//! shared by `lighting_build` (the M4 arenas) and `shadows_build` (M10's spell arena and rubble).
//! The materials `stone` and `plaster` must be imported; the rock and column meshes generated.

use concordia_core::math::{Quat, Vec3};
use serde_json::json;

use crate::scene_build::{Result, SceneBuilder};

/// The arena's geometry: a floor, a ring of eight pillars, an arch, rubble and two rocks.
pub fn arena(b: &mut SceneBuilder, (rock, column): (&str, &str)) -> Result<()> {
    b.place(
        "Floor",
        "builtin:mesh/plane",
        "stone",
        [0.0, 0.0, 0.0],
        [24.0, 1.0, 24.0],
    )?;
    for i in 0..8 {
        let a = std::f32::consts::TAU * i as f32 / 8.0;
        b.place(
            &format!("Pillar {i}"),
            column,
            "plaster",
            [7.0 * a.cos(), 1.75, 7.0 * a.sin()],
            [1.3, 1.0, 1.3],
        )?;
    }
    b.block("Arch west", "plaster", [-1.6, 1.4, -2.0], [0.5, 2.8, 0.8])?;
    b.block("Arch east", "plaster", [1.6, 1.4, -2.0], [0.5, 2.8, 0.8])?;
    b.block("Arch lintel", "plaster", [0.0, 3.0, -2.0], [3.7, 0.4, 0.8])?;
    let rubble = [
        ([-3.0f32, 0.15, 2.0], [0.6f32, 0.3, 0.5]),
        ([-2.4, 0.1, 2.6], [0.3, 0.2, 0.4]),
        ([2.8, 0.2, 1.5], [0.5, 0.4, 0.5]),
        ([3.4, 0.1, 2.2], [0.4, 0.2, 0.3]),
        ([0.5, 0.25, 3.5], [0.8, 0.5, 0.4]),
        ([-0.6, 0.12, 4.2], [0.35, 0.24, 0.35]),
    ];
    for (i, (at, size)) in rubble.into_iter().enumerate() {
        b.block(&format!("Rubble {i}"), "stone", at, size)?;
    }
    b.place(
        "Rock west",
        rock,
        "stone",
        [-4.5, 0.35, -3.5],
        [1.0, 1.0, 1.0],
    )?;
    b.place(
        "Rock east",
        rock,
        "stone",
        [4.0, 0.35, 4.5],
        [1.2, 1.0, 0.9],
    )?;
    Ok(())
}

/// Four shadowed spot lights and four shadowed point lights of several colours, each a sphere of
/// `radius` metres (0: points).
pub fn arena_lights(b: &mut SceneBuilder, radius: f32) -> Result<()> {
    let shadows = json!({"depth_bias": 1.0, "normal_bias": 1.0, "pcf": "X3"});
    let actor = b.actor().to_owned();
    let spots = [
        (
            [-5.0f32, 5.0, -5.0],
            [0.6f32, -1.0, 0.6],
            [1.0f32, 0.7, 0.4],
        ),
        ([5.0, 5.5, -5.0], [-0.6, -1.0, 0.5], [0.5, 0.7, 1.0]),
        ([5.0, 4.5, 5.0], [-0.5, -1.0, -0.6], [1.0, 0.5, 0.8]),
        ([-5.0, 5.0, 5.0], [0.6, -1.0, -0.5], [0.6, 1.0, 0.6]),
    ];
    for (i, (at, dir, color)) in spots.into_iter().enumerate() {
        let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::from(dir).normalize());
        b.call(
            "entity.spawn",
            json!({"components": {
                "Name": format!("Spot {i}"),
                "Transform": {"translation": at, "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
                "SpotLight": {"color": color, "intensity_lumens": 12000.0, "range": 16.0,
                    "inner_angle": 0.45, "outer_angle": 0.7, "shadows": shadows, "source_radius": radius},
            }, "actor": actor}),
        )?;
    }
    let points = [
        ([0.0f32, 1.6, 0.5], [1.0f32, 0.55, 0.25]),
        ([-3.5, 1.2, -1.0], [0.4, 0.6, 1.0]),
        ([3.0, 1.0, -3.0], [0.9, 0.3, 1.0]),
        ([2.0, 1.4, 3.0], [0.3, 1.0, 0.7]),
    ];
    for (i, (at, color)) in points.into_iter().enumerate() {
        b.call(
            "entity.spawn",
            json!({"components": {
                "Name": format!("Point {i}"),
                "Transform": {"translation": at, "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                "PointLight": {"color": color, "intensity_lumens": 3000.0, "range": 10.0, "shadows": shadows, "source_radius": radius},
            }, "actor": actor}),
        )?;
    }
    Ok(())
}
