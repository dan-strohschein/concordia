//! Builds M9's gate scenes (`examples/m9-photon`, Phase 9.0b6) through the Engine API as
//! `tool:photon-builder`. Every scene is a closed room (nothing outside to leak light in or out),
//! with an eye-level scene camera; the references add a high three-quarter view from a corner.
//! - `atrium`: a hall whose roof has a square opening; the sun falls through it onto the floor, and
//!   everything else is lit by its bounce (a red banner bleeds colour).
//! - `dark_room`: lit only by three emissive panels (no light, sun or sky).
//! - `door`: two rooms joined by a doorway; the lit room has a point light, the cameras' room only
//!   what comes through. The door stands open (swung against the lit room's wall); 9.6's dynamics
//!   gate closes it, lets GI settle, and opens it.
//! - `gallery`: a mirror, a glossy ball and a clear-coated block under two spot lights.
//! - `fog_hall`: a long hall lit by a sunbeam through high windows and two lamps, filled with
//!   fog, a translucent screen standing across it (M9 9.10a2).
//!
//! Our own work (CC0-1.0). `just photon-build` (from the repository root); scenes are written anew.

use std::path::Path;

use concordia_core::math::{Quat, Vec3};
use concordia_tests::scene_build::{Lens, Result, SceneBuilder};
use serde_json::json;

const ACTOR: &str = "tool:photon-builder";
const MATERIALS: [&str; 10] = [
    "materials/plaster.material.ron",
    "materials/floor.material.ron",
    "materials/banner_red.material.ron",
    "materials/panel_glow.material.ron",
    "materials/mirror.material.ron",
    "materials/glossy.material.ron",
    "materials/coated.material.ron",
    "materials/wood.material.ron",
    "materials/lamp_glow.material.ron",
    "materials/screen.material.ron",
];

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let project = root.join("examples/m9-photon");
    let mut b = SceneBuilder::open(&project, ACTOR, "photon-build")?;
    b.import_materials(&MATERIALS)?;
    b.fresh("scenes/atrium.scene.ron", "Atrium")?;
    atrium(&mut b)?;
    b.save()?;
    b.fresh("scenes/dark_room.scene.ron", "Dark room")?;
    dark_room(&mut b)?;
    b.save()?;
    b.fresh("scenes/door.scene.ron", "Door")?;
    door(&mut b)?;
    b.save()?;
    b.fresh("scenes/gallery.scene.ron", "Gallery")?;
    gallery(&mut b)?;
    b.save()?;
    b.fresh("scenes/fog_hall.scene.ron", "Fog hall")?;
    fog_hall(&mut b)?;
    b.save()?;
    Ok(())
}

/// A closed room of `size` (inside) on the floor at y = 0, walls `wall` thick, in `material`; the
/// ceiling is left out when `roof` is false (the caller builds its own).
fn room(b: &mut SceneBuilder, size: [f32; 3], wall: f32, roof: bool) -> Result<()> {
    let [w, h, d] = size;
    let (hw, hd) = (w / 2.0, d / 2.0);
    b.block(
        "Floor",
        "floor",
        [0.0, -wall / 2.0, 0.0],
        [w + 2.0 * wall, wall, d + 2.0 * wall],
    )?;
    if roof {
        b.block(
            "Ceiling",
            "plaster",
            [0.0, h + wall / 2.0, 0.0],
            [w + 2.0 * wall, wall, d + 2.0 * wall],
        )?;
    }
    b.block(
        "North wall",
        "plaster",
        [0.0, h / 2.0, -hd - wall / 2.0],
        [w + 2.0 * wall, h, wall],
    )?;
    b.block(
        "South wall",
        "plaster",
        [0.0, h / 2.0, hd + wall / 2.0],
        [w + 2.0 * wall, h, wall],
    )?;
    b.block(
        "West wall",
        "plaster",
        [-hw - wall / 2.0, h / 2.0, 0.0],
        [wall, h, d],
    )?;
    b.block(
        "East wall",
        "plaster",
        [hw + wall / 2.0, h / 2.0, 0.0],
        [wall, h, d],
    )?;
    Ok(())
}

/// A directional sun along `direction` of `lux`, shadowed.
fn sun(b: &mut SceneBuilder, direction: Vec3, lux: f32) -> Result<()> {
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, direction.normalize());
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Sun",
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
            "DirectionalLight": {"color": [1.0, 0.96, 0.9], "illuminance_lux": lux, "shadows": {
                "cascades": 3, "depth_bias": 0.02, "max_distance": 40.0, "normal_bias": 1.5, "pcf": "X3",
                "resolution": 2048, "split_lambda": 0.75, "stabilize": true}},
        }, "actor": ACTOR}),
    )?;
    Ok(())
}

/// A shadowed point light of `lumens` at `at`.
fn point(
    b: &mut SceneBuilder,
    name: &str,
    at: [f32; 3],
    color: [f32; 3],
    lumens: f32,
) -> Result<()> {
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": name,
            "Transform": {"translation": at, "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "PointLight": {"color": color, "intensity_lumens": lumens, "range": 20.0,
                "shadows": {"depth_bias": 1.0, "normal_bias": 1.0, "pcf": "X3"}},
        }, "actor": ACTOR}),
    )?;
    Ok(())
}

/// A shadowed spot light at `at` pointing along `direction` (0.5 rad inner, 0.8 rad outer cone).
fn spot(
    b: &mut SceneBuilder,
    name: &str,
    at: [f32; 3],
    direction: Vec3,
    lumens: f32,
) -> Result<()> {
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, direction.normalize());
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": name,
            "Transform": {"translation": at, "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
            "SpotLight": {"color": [1.0, 0.95, 0.88], "intensity_lumens": lumens, "range": 20.0,
                "inner_angle": 0.5, "outer_angle": 0.8,
                "shadows": {"depth_bias": 1.0, "normal_bias": 1.0, "pcf": "X3"}},
        }, "actor": ACTOR}),
    )?;
    Ok(())
}

/// `atrium`: a 12 × 8 × 12 m hall with a 4 m square opening in its roof, the sun high through it,
/// four columns round the opening and a red banner on the north wall.
fn atrium(b: &mut SceneBuilder) -> Result<()> {
    room(b, [12.0, 8.0, 12.0], 0.4, false)?;
    // The roof: four slabs round the 4 × 4 m opening.
    let y = 8.2;
    b.block("Roof north", "plaster", [0.0, y, -4.1], [12.8, 0.4, 4.6])?;
    b.block("Roof south", "plaster", [0.0, y, 4.1], [12.8, 0.4, 4.6])?;
    b.block("Roof west", "plaster", [-4.1, y, 0.0], [4.6, 0.4, 3.6])?;
    b.block("Roof east", "plaster", [4.1, y, 0.0], [4.6, 0.4, 3.6])?;
    for (i, (x, z)) in [(-2.4, -2.4), (2.4, -2.4), (-2.4, 2.4), (2.4, 2.4)]
        .into_iter()
        .enumerate()
    {
        b.block(
            &format!("Column {i}"),
            "plaster",
            [x, 4.0, z],
            [0.6, 8.0, 0.6],
        )?;
    }
    b.block("Banner", "banner_red", [0.0, 4.0, -5.9], [3.0, 5.0, 0.15])?;
    b.block("Bench", "wood", [-3.5, 0.25, 3.0], [2.0, 0.5, 0.6])?;
    sun(b, Vec3::new(0.25, -1.0, 0.15), 100_000.0)?;
    b.camera(
        Vec3::new(-4.5, 1.7, 5.0),
        Vec3::new(1.0, 2.5, -3.0),
        Lens {
            exposure_ev100: 11.0,
            fov_y: 1.05,
            far: 100.0,
        },
    )
}

/// `dark_room`: an 8 × 4 × 8 m room lit only by three glowing panels (two on walls, one standing).
fn dark_room(b: &mut SceneBuilder) -> Result<()> {
    room(b, [8.0, 4.0, 8.0], 0.3, true)?;
    b.block(
        "Panel north",
        "panel_glow",
        [-1.5, 2.2, -3.92],
        [1.6, 0.8, 0.05],
    )?;
    b.block(
        "Panel east",
        "panel_glow",
        [3.92, 1.8, 1.0],
        [0.05, 0.8, 1.6],
    )?;
    b.block(
        "Panel standing",
        "panel_glow",
        [1.0, 0.6, 1.5],
        [0.05, 1.2, 0.6],
    )?;
    b.block("Plinth", "plaster", [-1.0, 0.5, 0.0], [1.0, 1.0, 1.0])?;
    b.block("Low table", "wood", [1.8, 0.35, -1.2], [1.4, 0.7, 0.8])?;
    b.camera(
        Vec3::new(-3.2, 1.6, 3.2),
        Vec3::new(1.0, 1.0, -1.0),
        Lens {
            exposure_ev100: 5.0,
            fov_y: 1.1,
            far: 50.0,
        },
    )
}

/// `door`: two 6 × 3.5 × 6 m rooms side by side along x, joined by a 1.2 × 2.2 m doorway in their
/// 20 cm party wall. The west room holds a point light; the east room (the camera's) gets only what
/// comes through the doorway. The "Door" stands open, swung against the west room's side of the
/// wall (closed, it is a 0.08 × 2.2 × 1.2 m block centred in the doorway).
fn door(b: &mut SceneBuilder) -> Result<()> {
    let (h, wall) = (3.5f32, 0.2f32);
    b.block(
        "Floor",
        "floor",
        [0.0, -wall / 2.0, 0.0],
        [12.0 + 3.0 * wall, wall, 6.0 + 2.0 * wall],
    )?;
    b.block(
        "Ceiling",
        "plaster",
        [0.0, h + wall / 2.0, 0.0],
        [12.0 + 3.0 * wall, wall, 6.0 + 2.0 * wall],
    )?;
    for (name, z) in [
        ("North wall", -3.0 - wall / 2.0),
        ("South wall", 3.0 + wall / 2.0),
    ] {
        b.block(
            name,
            "plaster",
            [0.0, h / 2.0, z],
            [12.0 + 3.0 * wall, h, wall],
        )?;
    }
    b.block(
        "West wall",
        "plaster",
        [-6.0 - wall * 1.5, h / 2.0, 0.0],
        [wall, h, 6.0],
    )?;
    b.block(
        "East wall",
        "plaster",
        [6.0 + wall * 1.5, h / 2.0, 0.0],
        [wall, h, 6.0],
    )?;
    // The party wall at x = 0 with its doorway (z in [-0.6, 0.6], y in [0, 2.2]).
    b.block(
        "Party wall north",
        "plaster",
        [0.0, h / 2.0, -1.8],
        [wall, h, 2.4],
    )?;
    b.block(
        "Party wall south",
        "plaster",
        [0.0, h / 2.0, 1.8],
        [wall, h, 2.4],
    )?;
    b.block(
        "Lintel",
        "plaster",
        [0.0, 2.2 + (h - 2.2) / 2.0, 0.0],
        [wall, h - 2.2, 1.2],
    )?;
    b.block("Door", "wood", [-0.7, 1.1, -0.64], [1.2, 2.2, 0.08])?;
    point(b, "Lamp", [-3.0, 2.6, 0.0], [1.0, 0.9, 0.75], 4000.0)?;
    b.block("Crate", "wood", [-3.5, 0.4, -1.5], [0.8, 0.8, 0.8])?;
    b.block("Pillar", "plaster", [3.0, 1.0, 1.0], [0.5, 2.0, 0.5])?;
    b.camera(
        Vec3::new(5.4, 1.6, 2.4),
        Vec3::new(0.0, 1.1, -0.3),
        Lens {
            exposure_ev100: 6.0,
            fov_y: 1.1,
            far: 50.0,
        },
    )
}

/// `gallery`: a 10 × 5 × 8 m room with a tall mirror, a glossy ball and a clear-coated block, under
/// two spot lights and a ceiling fill, with coloured blocks to reflect.
fn gallery(b: &mut SceneBuilder) -> Result<()> {
    room(b, [10.0, 5.0, 8.0], 0.3, true)?;
    b.block("Mirror", "mirror", [0.0, 1.6, -3.9], [3.0, 2.8, 0.1])?;
    b.place(
        "Glossy ball",
        "builtin:mesh/sphere",
        "glossy",
        [-2.0, 0.6, -0.5],
        [1.2, 1.2, 1.2],
    )?;
    b.block("Coated block", "coated", [2.0, 0.6, -0.8], [1.6, 1.2, 1.0])?;
    b.block(
        "Red block",
        "banner_red",
        [-3.2, 0.75, 2.2],
        [1.0, 1.5, 1.0],
    )?;
    b.block("Wood block", "wood", [3.4, 0.5, 2.4], [1.2, 1.0, 1.2])?;
    spot(
        b,
        "Spot west",
        [-2.5, 4.8, 1.5],
        Vec3::new(0.1, -1.0, -0.6),
        20_000.0,
    )?;
    spot(
        b,
        "Spot east",
        [2.5, 4.8, 1.5],
        Vec3::new(-0.1, -1.0, -0.7),
        20_000.0,
    )?;
    point(b, "Fill", [0.0, 4.6, 2.5], [1.0, 0.95, 0.9], 3000.0)?;
    b.camera(
        Vec3::new(-1.5, 1.7, 3.6),
        Vec3::new(0.5, 1.2, -3.0),
        Lens {
            exposure_ev100: 6.5,
            fov_y: 1.0,
            far: 50.0,
        },
    )
}

/// `fog_hall`: a 20 × 6 × 8 m hall, a sunbeam through two high windows in its south wall, columns
/// down both sides, two glowing lamps at the far end, homogeneous fog (extinction 0.04 per metre:
/// τ 0.8 down the hall) and a translucent screen (alpha 0.35) standing across it before the lamps.
fn fog_hall(b: &mut SceneBuilder) -> Result<()> {
    let (w, h, d, wall) = (20.0f32, 6.0f32, 8.0f32, 0.4f32);
    b.block(
        "Floor",
        "floor",
        [0.0, -wall / 2.0, 0.0],
        [w + 2.0 * wall, wall, d + 2.0 * wall],
    )?;
    b.block(
        "Ceiling",
        "plaster",
        [0.0, h + wall / 2.0, 0.0],
        [w + 2.0 * wall, wall, d + 2.0 * wall],
    )?;
    b.block(
        "North wall",
        "plaster",
        [0.0, h / 2.0, -d / 2.0 - wall / 2.0],
        [w + 2.0 * wall, h, wall],
    )?;
    b.block(
        "West wall",
        "plaster",
        [-w / 2.0 - wall / 2.0, h / 2.0, 0.0],
        [wall, h, d],
    )?;
    b.block(
        "East wall",
        "plaster",
        [w / 2.0 + wall / 2.0, h / 2.0, 0.0],
        [wall, h, d],
    )?;
    // The south wall, with two 2 × 1.5 m windows at x = -4 and 4, 3.5–5 m up.
    let z = d / 2.0 + wall / 2.0;
    b.block(
        "South wall low",
        "plaster",
        [0.0, 1.75, z],
        [w + 2.0 * wall, 3.5, wall],
    )?;
    b.block(
        "South wall high",
        "plaster",
        [0.0, 5.5, z],
        [w + 2.0 * wall, 1.0, wall],
    )?;
    // Piers between and beside the windows (x in [-5, -3] and [3, 5]).
    let piers = [
        ("South pier west", -7.7, 5.4),
        ("South pier middle", 0.0, 6.0),
        ("South pier east", 7.7, 5.4),
    ];
    for (name, x, len) in piers {
        b.block(name, "plaster", [x, 4.25, z], [len, 1.5, wall])?;
    }
    for i in 0..4 {
        let x = -6.0 + 4.0 * i as f32;
        b.block(
            &format!("Column north {i}"),
            "plaster",
            [x, h / 2.0, -2.8],
            [0.5, h, 0.5],
        )?;
        b.block(
            &format!("Column south {i}"),
            "plaster",
            [x, h / 2.0, 2.8],
            [0.5, h, 0.5],
        )?;
    }
    b.place(
        "Lamp west",
        "builtin:mesh/sphere",
        "lamp_glow",
        [8.8, 2.0, -1.5],
        [0.4, 0.4, 0.4],
    )?;
    b.place(
        "Lamp east",
        "builtin:mesh/sphere",
        "lamp_glow",
        [8.8, 2.0, 1.5],
        [0.4, 0.4, 0.4],
    )?;
    b.block("Screen", "screen", [3.0, 1.5, 0.0], [0.05, 3.0, 4.0])?;
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Fog",
            "Fog": {"density": 0.04, "albedo": [0.9, 0.9, 0.9], "anisotropy": 0.3,
                "height_falloff": 0.0, "base_height": 0.0},
        }, "actor": ACTOR}),
    )?;
    sun(b, Vec3::new(0.2, -0.75, -0.65), 100_000.0)?;
    b.camera(
        Vec3::new(-8.5, 1.7, 0.0),
        Vec3::new(4.0, 2.2, 0.0),
        Lens {
            exposure_ev100: 10.0,
            fov_y: 1.0,
            far: 100.0,
        },
    )
}
