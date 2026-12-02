//! Builds M10's gate scenes (`examples/m10-shadows`, phase 10.0) through the Engine API as
//! `tool:shadows-builder`:
//! - `lantern_hall`: a 48 × 28 m hall (no roof) of crate rows, about 2,000 still casters, lit by
//!   20 shadowed lanterns; 32 walkers (`Movable` capsules) stand in the aisles.
//! - `spell_arena`: M4's arena (`concordia_tests::arena`) under 24 shadowed spot lights in a ring
//!   and 24 shadowed point lights over a grid, 16 of them named `Moving …`, with 64 characters,
//!   seen from M4's isometric view.
//! - `glass_hall`: a 16 × 10 m hall whose south windows hold red, amber and blue stained glass (and
//!   one open) in the sun, filled with fog; a lamp behind a translucent screen at the east end,
//!   alpha-cutout foliage under a spot light at the west end, a small `Moving glass` pane in the
//!   red beam, a `Moving crate` in the open one and a casting `Smoke puff` (M10 10.3b) in the
//!   amber one.
//! - `rubble`: M4's `spell_arena_soft` (the arena under its eight 0.4 m lights) with the camera low
//!   over the rubble, where PCSS under-softens (M4 4.7d).
//!
//! Our own work (CC0-1.0). `just shadows-build` (from the repository root); scenes, materials and
//! the generated meshes' and texture's sidecars are written anew.

use std::path::Path;

use concordia_core::math::{Quat, Vec3};
use concordia_tests::arena::{arena, arena_lights};
use concordia_tests::scene_build::{Lens, Result, SceneBuilder, Slab};
use concordia_tests::shadow_gate::{
    GLASS_HALL_SUN, SMOKE_ALPHA, SMOKE_SIZE, SMOKE_SPRITES, WINDOWS, smoke_puff,
};
use serde_json::json;

const ACTOR: &str = "tool:shadows-builder";

/// Opaque surfaces: name, base colour, roughness.
const SURFACES: [(&str, [f32; 3], f32); 6] = [
    ("stone", [0.32, 0.31, 0.3], 0.85),
    ("plaster", [0.72, 0.7, 0.66], 0.9),
    ("floor", [0.5, 0.48, 0.45], 0.8),
    ("wood", [0.36, 0.24, 0.14], 0.7),
    ("crate", [0.46, 0.33, 0.2], 0.75),
    ("cloth", [0.45, 0.38, 0.32], 0.9),
];

/// Blended surfaces: name, base colour and alpha, roughness.
const GLASS: [(&str, [f32; 4], f32); 4] = [
    ("glass_red", [0.9, 0.15, 0.1, 0.5], 0.1),
    ("glass_amber", [0.95, 0.65, 0.15, 0.5], 0.1),
    ("glass_blue", [0.15, 0.35, 0.95, 0.5], 0.1),
    ("screen", [0.82, 0.86, 0.9, 0.35], 0.5),
];

/// The generated meshes' refs.
struct Meshes {
    rock: String,
    column: String,
    capsule: String,
}

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let project = root.join("examples/m10-shadows");
    std::fs::create_dir_all(project.join("materials"))?;
    // Thousands of spawns: the journal isn't synced to disk after each (the scene file is the
    // result).
    let mut loaded = concordia_app::Project::load(&project)?;
    loaded.manifest.journal.sync = false;
    let mut b = SceneBuilder::open_project(loaded, ACTOR, "shadows-build")?;
    materials(&mut b)?;
    let meshes = meshes(&mut b)?;
    b.fresh("scenes/lantern_hall.scene.ron", "Lantern hall")?;
    lantern_hall(&mut b, &meshes.capsule)?;
    b.save()?;
    b.fresh("scenes/spell_arena.scene.ron", "Spell arena")?;
    spell_arena(&mut b, &meshes)?;
    b.save()?;
    let smoke = smoke_effect(&mut b, &project)?;
    b.fresh("scenes/glass_hall.scene.ron", "Glass hall")?;
    glass_hall(&mut b, &smoke)?;
    b.save()?;
    b.fresh("scenes/rubble.scene.ron", "Rubble")?;
    arena(&mut b, (&meshes.rock, &meshes.column))?;
    arena_lights(&mut b, 0.4)?;
    rubble_camera(&mut b)?;
    b.save()?;
    Ok(())
}

/// Writes and imports every material, the foliage's with its generated leaf texture.
fn materials(b: &mut SceneBuilder) -> Result<()> {
    for (name, [r, g, bl], roughness) in SURFACES {
        let slab = Slab {
            color: [r, g, bl, 1.0],
            roughness,
            ..Slab::default()
        };
        b.write_material(name, "Opaque", false, &slab)?;
    }
    for (name, color, roughness) in GLASS {
        let slab = Slab {
            color,
            roughness,
            ..Slab::default()
        };
        b.write_material(name, "Blend", false, &slab)?;
    }
    let slab = Slab {
        color: [1.0, 1.0, 1.0, 1.0],
        roughness: 1.0,
        ..Slab::default()
    };
    b.write_material("smoke", "Opaque", true, &slab)?;
    let leaves = leaf_texture(b)?;
    let slab = Slab {
        color: [0.45, 0.75, 0.35, 1.0],
        roughness: 0.8,
        color_texture: Some(leaves),
        ..Slab::default()
    };
    b.write_material("foliage", "Mask(cutoff: 0.7)", false, &slab)?;
    Ok(())
}

/// Leaves: Worley cells, opaque green near each cell's point and clear between (cut out at 0.7),
/// 256², tiling.
fn leaf_texture(b: &mut SceneBuilder) -> Result<String> {
    let out = b.call(
        "gen.run",
        json!({"provider": "texture", "seed": 5, "path": "textures/leaves.png", "actor": ACTOR,
               "request": {"size": 256, "pattern": {"Noise": {"kind": "Worley", "cells": 4, "octaves": 1}},
                           "colors": [[120, 200, 90, 255], [120, 200, 90, 0]]}}),
    )?;
    let id = out["id"].as_str().ok_or("an asset id")?;
    Ok(format!("asset:{id}"))
}

/// The arena's rock and column (M4's recipes) and the walkers' capsule (1.7 m tall).
fn meshes(b: &mut SceneBuilder) -> Result<Meshes> {
    let rock = b.generate(
        "assets/rock.glb",
        json!({"Rock": {"detail": 96, "lumps": 4, "roughness": 0.2, "size": [1.4, 0.9, 1.1], "strata": 0.4}}),
        7,
    )?;
    let column = b.generate(
        "assets/column.glb",
        json!({"Cylinder": {"radius": 0.22, "height": 3.5, "segments": 32}}),
        1,
    )?;
    let capsule = b.generate(
        "assets/capsule.glb",
        json!({"Capsule": {"radius": 0.25, "height": 1.2, "segments": 24, "rings": 6}}),
        1,
    )?;
    Ok(Meshes {
        rock,
        column,
        capsule,
    })
}

/// A shadow-casting `Movable` capsule named `name` standing at (`x`, `z`).
fn walker(b: &mut SceneBuilder, name: &str, capsule: &str, (x, z): (f32, f32)) -> Result<()> {
    let material = b.material("cloth");
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": name,
            "Transform": {"translation": [x, 0.85, z], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "MeshRenderer": {"mesh": capsule, "material": material, "cast_shadows": true, "mobility": "Movable"},
        }, "actor": ACTOR}),
    )?;
    Ok(())
}

/// A shadowed point light (`radius` metres across: 0 for a point).
fn point(
    b: &mut SceneBuilder,
    name: &str,
    at: [f32; 3],
    (color, lumens, range): ([f32; 3], f32, f32),
) -> Result<()> {
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": name,
            "Transform": {"translation": at, "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "PointLight": {"color": color, "intensity_lumens": lumens, "range": range,
                "shadows": {"depth_bias": 1.0, "normal_bias": 1.0, "pcf": "X3"}},
        }, "actor": ACTOR}),
    )?;
    Ok(())
}

/// A shadowed spot light at `at` aimed at `target`, with cone angles `cone` (inner, outer).
fn spot(
    b: &mut SceneBuilder,
    name: &str,
    (at, target): ([f32; 3], [f32; 3]),
    (color, lumens, range): ([f32; 3], f32, f32),
    (inner, outer): (f32, f32),
) -> Result<()> {
    let direction = Vec3::from(target) - Vec3::from(at);
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, direction.normalize());
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": name,
            "Transform": {"translation": at, "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
            "SpotLight": {"color": color, "intensity_lumens": lumens, "range": range,
                "inner_angle": inner, "outer_angle": outer,
                "shadows": {"depth_bias": 1.0, "normal_bias": 1.0, "pcf": "X3"}},
        }, "actor": ACTOR}),
    )?;
    Ok(())
}

/// Crates stacked in a row cell (`row`, `cell`): 1–4, by a fixed pattern.
fn stack_height(row: u32, cell: u32) -> u32 {
    1 + (cell * 7 + row * 13) % 4
}

/// `lantern_hall`: 13 rows of crate stacks (72 cells each, a cross aisle every 12, 1–4 crates
/// high: 2,136 crates), 20 shadowed lanterns over the aisles, 32 walkers, an eye-level camera
/// down an aisle.
fn lantern_hall(b: &mut SceneBuilder, capsule: &str) -> Result<()> {
    b.room([48.0, 5.0, 28.0], 0.4, false)?;
    let mut crates = 0;
    for row in 0..13u32 {
        let z = -12.0 + 2.0 * row as f32;
        for cell in (0..72u32).filter(|c| c % 12 != 5) {
            let x = -22.0 + 0.62 * cell as f32;
            for level in 0..stack_height(row, cell) {
                let y = 0.25 + 0.5 * level as f32;
                let name = format!("Crate {row}-{cell}-{level}");
                b.block(&name, "crate", [x, y, z], [0.56, 0.48, 0.7])?;
                crates += 1;
            }
        }
    }
    println!("lantern hall: {crates} crates");
    for w in 0..32u32 {
        let z = -11.0 + 2.0 * (w % 12) as f32;
        let x = -20.0 + (w as f32 * 13.7) % 40.0;
        walker(b, &format!("Walker {w}"), capsule, (x, z))?;
    }
    for i in 0..20u32 {
        let (c, r) = (i % 5, i / 5);
        let at = [-19.2 + 9.6 * c as f32, 3.8, -9.0 + 6.0 * r as f32];
        point(
            b,
            &format!("Lantern {i}"),
            at,
            ([1.0, 0.75, 0.45], 4000.0, 14.0),
        )?;
    }
    b.camera(
        Vec3::new(-23.0, 1.7, -9.0),
        Vec3::new(0.0, 1.0, -9.0),
        Lens {
            exposure_ev100: 5.0,
            fov_y: 1.0,
            far: 200.0,
        },
    )
}

/// The arena's 24 spot light colours, cycled.
const COLORS: [[f32; 3]; 4] = [
    [1.0, 0.7, 0.4],
    [0.5, 0.7, 1.0],
    [1.0, 0.5, 0.8],
    [0.6, 1.0, 0.6],
];

/// `spell_arena`: M4's arena under 24 shadowed spots (a ring 10 m out, 5.5 m up, aimed 3 m from
/// the centre) and 24 shadowed points (a 6 × 4 grid 2.4 m up), the first 8 of each `Moving …`;
/// 64 characters on two rings; M4's isometric view.
fn spell_arena(b: &mut SceneBuilder, meshes: &Meshes) -> Result<()> {
    arena(b, (&meshes.rock, &meshes.column))?;
    for i in 0..24u32 {
        let a = std::f32::consts::TAU * i as f32 / 24.0;
        let at = [10.0 * a.cos(), 5.5, 10.0 * a.sin()];
        let target = [3.0 * a.cos(), 0.0, 3.0 * a.sin()];
        let name = match i < 8 {
            true => format!("Moving spot {i}"),
            false => format!("Spot {i}"),
        };
        let light = (COLORS[i as usize % 4], 5000.0, 18.0);
        spot(b, &name, (at, target), light, (0.35, 0.55))?;
    }
    for i in 0..24u32 {
        let (c, r) = (i % 6, i / 6);
        let at = [-7.5 + 3.0 * c as f32, 2.4, -6.0 + 4.0 * r as f32];
        let name = match i < 8 {
            true => format!("Moving point {i}"),
            false => format!("Point {i}"),
        };
        let color = COLORS[(i as usize + 1) % 4];
        point(b, &name, at, (color, 1200.0, 8.0))?;
    }
    for i in 0..64u32 {
        let (ring, k) = (i / 32, i % 32);
        let a = std::f32::consts::TAU * (k as f32 + 0.5 * ring as f32) / 32.0;
        let radius = 5.0 + ring as f32;
        let at = (radius * a.cos(), radius * a.sin());
        walker(b, &format!("Character {i}"), &meshes.capsule, at)?;
    }
    b.camera(
        Vec3::new(-22.0, 22.0, 16.0),
        Vec3::new(0.0, 0.5, 0.0),
        Lens {
            exposure_ev100: 6.0,
            fov_y: 24f32.to_radians(),
            far: 1000.0,
        },
    )
}

/// The glass hall's south wall at z = 5 + wall / 2, with four 2.4 m windows 1.6–4.0 m up (x
/// centred at −6, −2, 2 and 6): stained glass in three, the fourth open.
fn glass_wall(b: &mut SceneBuilder, (w, h, wall): (f32, f32, f32)) -> Result<()> {
    let z = 5.0 + wall / 2.0;
    b.block(
        "South wall low",
        "plaster",
        [0.0, 0.8, z],
        [w + 2.0 * wall, 1.6, wall],
    )?;
    let high = h - 4.0;
    b.block(
        "South wall high",
        "plaster",
        [0.0, 4.0 + high / 2.0, z],
        [w + 2.0 * wall, high, wall],
    )?;
    let piers = [
        (-8.4f32, -7.2f32),
        (-4.8, -3.2),
        (-0.8, 0.8),
        (3.2, 4.8),
        (7.2, 8.4),
    ];
    for (i, (x0, x1)) in piers.into_iter().enumerate() {
        let at = [(x0 + x1) / 2.0, 2.8, z];
        b.block(
            &format!("South pier {i}"),
            "plaster",
            at,
            [x1 - x0, 2.4, wall],
        )?;
    }
    for (name, material, x) in WINDOWS {
        if let Some(material) = material {
            b.block(name, material, [x, 2.8, 5.0], [2.4, 2.4, 0.04])?;
        }
    }
    Ok(())
}

/// `glass_hall`: a 16 × 6 × 10 m hall with fog (0.05 per metre), the sun through three stained
/// glass windows and an open one onto the floor, a lamp behind a translucent screen at the east
/// end, three cut-out foliage panels under a spot light at the west end, a small blue pane
/// (`Moving glass`) in the red beam and a crate (`Moving crate`, `Movable`) in the open beam.
fn glass_hall(b: &mut SceneBuilder, smoke: &str) -> Result<()> {
    let (w, h, d, wall) = (16.0f32, 6.0f32, 10.0f32, 0.4f32);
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
    let north = -d / 2.0 - wall / 2.0;
    b.block(
        "North wall",
        "plaster",
        [0.0, h / 2.0, north],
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
    glass_wall(b, (w, h, wall))?;
    b.block(
        "Moving glass",
        "glass_blue",
        [-6.0, 3.6, 3.0],
        [1.0, 1.0, 0.04],
    )?;
    let crate_material = b.material("crate");
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Moving crate",
            "Transform": {"translation": [2.0, 0.3, 1.3], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [0.6, 0.6, 0.6]},
            "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": crate_material, "cast_shadows": true, "mobility": "Movable"},
        }, "actor": ACTOR}),
    )?;
    b.block("Screen", "screen", [5.0, 1.6, -2.0], [0.05, 3.2, 3.5])?;
    point(
        b,
        "Lamp",
        [6.8, 2.0, -2.0],
        ([1.0, 0.85, 0.65], 60_000.0, 16.0),
    )?;
    for (i, z) in [-3.6f32, -1.8, 0.0].into_iter().enumerate() {
        b.block(
            &format!("Foliage {i}"),
            "foliage",
            [-6.0, 1.2, z],
            [0.02, 2.0, 1.6],
        )?;
    }
    spot(
        b,
        "Garden spot",
        ([-2.5, 4.5, -1.8], [-7.8, 0.5, -1.8]),
        ([1.0, 0.95, 0.85], 40_000.0, 14.0),
        (0.5, 0.8),
    )?;
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Fog",
            "Fog": {"density": 0.05, "albedo": [0.9, 0.9, 0.9], "anisotropy": 0.3,
                "height_falloff": 0.0, "base_height": 0.0},
        }, "actor": ACTOR}),
    )?;
    let [x, y, z] = smoke_puff();
    b.call(
        "entity.spawn",
        json!({"components": {
            "Name": "Smoke puff",
            "Transform": {"translation": [x, y, z], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "VfxEffect": {"effect": smoke, "params": {}, "seed": 7},
        }, "actor": ACTOR}),
    )?;
    sun(b, Vec3::from(GLASS_HALL_SUN), 30_000.0)?;
    b.camera(
        Vec3::new(-5.2, 1.8, 2.5),
        Vec3::new(6.0, 1.2, -1.5),
        Lens {
            exposure_ev100: 9.0,
            fov_y: 1.05,
            far: 100.0,
        },
    )
}

/// The smoke puff's effect (`vfx/smoke.vfx.ron`, M10 10.3b): `SMOKE_SPRITES` grey sprites burst
/// at one point, `SMOKE_SIZE` wide with alpha `SMOKE_ALPHA`, living for good and casting shadows;
/// written canonically and imported, its ref returned.
fn smoke_effect(b: &mut SceneBuilder, project: &Path) -> Result<String> {
    let material = b.material("smoke");
    let (size, alpha) = (SMOKE_SIZE, SMOKE_ALPHA);
    let text = format!(
        r#"Effect(version: 1, emitters: {{ "puff": (capacity: 8, sim_space: Local,
            bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
            spawn: [Burst(at: 0.0, count: {SMOKE_SPRITES})],
            spawn_stack: [
                (module: "builtin:vfx-module/spawn_point", args: {{}}),
                (module: "builtin:vfx-module/init_lifetime", args: {{ "shortest": Lit(F32(1000.0)), "longest": Lit(F32(1000.0)) }}),
            ],
            update_stack: [
                (module: "builtin:vfx-module/color_over_life", args: {{ "start": Lit(Float4((0.6, 0.6, 0.6, {alpha:?}))), "end": Lit(Float4((0.6, 0.6, 0.6, {alpha:?}))) }}),
                (module: "builtin:vfx-module/size_over_life", args: {{ "start": Lit(Float2(({size:?}, {size:?}))), "end": Lit(Float2(({size:?}, {size:?}))) }}),
            ],
            renderers: [Sprite(material: "{material}", blend: PremultipliedAlpha, lighting: Unlit,
                facing: Camera, sort: None, cast_shadows: true)]) }})"#
    );
    let effect = concordia_sparx::read_effect(&text).map_err(|d| format!("smoke: {d:#?}"))?;
    let path = "vfx/smoke.vfx.ron";
    std::fs::create_dir_all(project.join("vfx"))?;
    std::fs::write(project.join(path), concordia_sparx::write_effect(&effect)?)?;
    b.import(path)
}

/// A shadowed sun along `direction` of `lux` (M9's settings).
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

/// `rubble`'s camera: low over M4's rubble (z 1.5–4.2 m) from the south, beside pillar 2.
fn rubble_camera(b: &mut SceneBuilder) -> Result<()> {
    b.camera(
        Vec3::new(-1.5, 2.2, 6.2),
        Vec3::new(0.3, 0.1, 2.8),
        Lens {
            exposure_ev100: 6.0,
            fov_y: 0.8,
            far: 1000.0,
        },
    )
}
