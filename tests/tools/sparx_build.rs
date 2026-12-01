//! Builds M11's gate content (`examples/m11-sparx`, phases 11.0 and 11.13) through the Engine API
//! as `tool:sparx-builder`: the flame flipbook (drawn by `concordia_tests::sparx`), the smoke
//! puff, the glow and the shard mesh (`gen.run`), the particle and scene materials, the seven effects
//! (written canonically, naming their materials by asset id) and the seven scenes.
//! - `campfire`: logs on a stone floor; flipbook flames, curl-noise embers and sorted smoke, the
//!   flames' `heat` bound to the fire's point light through `game_params`.
//! - `spark_fountain`: two fountains over a stepped floor, colliding through `scene_depth` and
//!   through `scene_sdf`; the lowest step lies off screen, behind the camera.
//! - `comet_trail`: a ribbon behind a comet orbiting on an Event graph, spawned per metre.
//! - `shard_burst`: mesh shards from a `VfxBurst` a gameplay module (`scripts/shard-timer`, built
//!   by `just wasm`) raises every 1.5 s.
//! - `million_motes`: 1,000,000 particles in one pool (gravity, drag, curl noise).
//! - `brazier_hall`: 128 campfires on pedestals, seen from an isometric (orthographic) camera.
//! - `glass_and_fog`: a lit smoke column between two glass panels in fog, under Photon, half in
//!   the shadow of a beam.
//!
//! Our own work (CC0-1.0). `just sparx-build` (from the repository root); every file is written
//! anew, keeping existing asset ids (their sidecars).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use concordia_core::math::{Quat, Vec3};
use concordia_tests::scene_build::{Lens, Result, SceneBuilder};
use concordia_tests::sparx::{self, BRAZIERS};
use serde_json::{Value, json};

const ACTOR: &str = "tool:sparx-builder";

/// The particle glows' emissive strengths (scene-referred at the scenes' EV 4).
const FLAME: f32 = 40.0;
const EMBER: f32 = 60.0;
const SPARK: f32 = 80.0;
const COMET: f32 = 50.0;
const MOTE: f32 = 2.0;
/// The campfire smoke's emission: its grey at about the brightness it had screen-referred.
const SMOKE: f32 = 18.0;

/// Surface materials (`materials/<name>.material.ron`): name, colour, roughness, alpha.
const SURFACES: [(&str, [f32; 4], f32); 5] = [
    ("stone", [0.32, 0.31, 0.3, 1.0], 0.85),
    ("wood", [0.26, 0.16, 0.09, 1.0], 0.7),
    ("bronze", [0.45, 0.3, 0.16, 1.0], 0.45),
    ("plaster", [0.72, 0.7, 0.66, 1.0], 0.9),
    ("glass", [0.82, 0.88, 0.92, 0.3], 0.08),
];

fn main() -> Result<()> {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/m11-sparx");
    sparx::write_flipbook(&project)?;
    let mut b = SceneBuilder::open(&project, ACTOR, "sparx-build")?;
    let mut ids = BTreeMap::new();
    ids.insert("flipbook", import(&mut b, sparx::FLIPBOOK)?);
    ids.insert("smoke_puff", smoke_texture(&mut b)?);
    ids.insert("glow", glow_texture(&mut b)?);
    ids.insert("shard_mesh", shard_mesh(&mut b)?);
    for (name, color, roughness) in SURFACES {
        let alpha = match color[3] < 1.0 {
            true => "Blend",
            false => "Opaque",
        };
        let slab = Slab {
            color,
            roughness,
            ..Slab::default()
        };
        ids.insert(name, material(&mut b, &project, name, alpha, false, &slab)?);
    }
    particle_materials(&mut b, &project, &mut ids)?;
    for (name, template) in EFFECT_TEMPLATES {
        let path = sparx::effect_path(name);
        write_effect(&project.join(&path), template, &ids)?;
        ids.insert(name, import(&mut b, &path)?);
    }
    let scenes: [(&str, &str, Builder); 7] = [
        ("campfire", "Campfire", campfire),
        ("spark_fountain", "Spark fountain", spark_fountain),
        ("comet_trail", "Comet trail", comet_trail),
        ("shard_burst", "Shard burst", shard_burst),
        ("million_motes", "Million motes", million_motes),
        ("brazier_hall", "Brazier hall", brazier_hall),
        ("glass_and_fog", "Glass and fog", glass_and_fog),
    ];
    for (file, title, build) in scenes {
        b.fresh(&format!("scenes/{file}.scene.ron"), title)?;
        build(&mut b, &ids)?;
        b.save()?;
    }
    Ok(())
}

/// A scene's builder over the imported assets' refs.
type Builder = fn(&mut SceneBuilder, &BTreeMap<&str, String>) -> Result<()>;

/// Imports `path` (project-relative); its `asset:` ref.
fn import(b: &mut SceneBuilder, path: &str) -> Result<String> {
    let out = b.call("asset.import", json!({"path": path, "actor": ACTOR}))?;
    let id = out["id"].as_str().ok_or("an asset id")?;
    Ok(format!("asset:{id}"))
}

/// The smoke puff: soft fractal noise from clear to grey-white, 128 × 128, fading to clear at
/// a circle's edge (a radial mask), so a sprite shows no square border.
fn smoke_texture(b: &mut SceneBuilder) -> Result<String> {
    generated_texture(
        b,
        json!({"size": 128, "pattern": {"Noise": {"kind": "Value", "cells": 4, "octaves": 3}},
               "colors": [[255, 255, 255, 0], [228, 226, 222, 255]], "mask": "Radial"}),
        "textures/smoke_puff.png",
    )
}

/// The glow: white, opaque at the centre and clear at a circle's edge, 64 × 64 (the sparks',
/// embers', comet head's and motes' sprite).
fn glow_texture(b: &mut SceneBuilder) -> Result<String> {
    generated_texture(
        b,
        json!({"size": 64, "pattern": "Flat",
               "colors": [[255, 255, 255, 0], [255, 255, 255, 255]], "mask": "Radial"}),
        "textures/glow.png",
    )
}

/// Generates `request` (the texture provider) into `path`; its ref.
fn generated_texture(b: &mut SceneBuilder, request: Value, path: &str) -> Result<String> {
    let out = b.call(
        "gen.run",
        json!({"provider": "texture", "request": request, "seed": 11, "path": path,
               "actor": ACTOR}),
    )?;
    let id = out["id"].as_str().ok_or("an asset id")?;
    Ok(format!("asset:{id}"))
}

/// The shard: a thin six-sided crystal extruded 4 cm, about 18 cm long.
fn shard_mesh(b: &mut SceneBuilder) -> Result<String> {
    let profile = [
        [0.0, -0.09],
        [0.03, -0.05],
        [0.035, 0.04],
        [0.0, 0.09],
        [-0.03, 0.05],
        [-0.035, -0.03],
    ];
    let out = b.call(
        "gen.run",
        json!({"provider": "mesh", "request": {"Extrude": {"profile": profile, "depth": 0.04}},
               "seed": 11, "path": "meshes/shard.glb", "actor": ACTOR}),
    )?;
    let id = out["id"].as_str().ok_or("an asset id")?;
    let mesh = out["sub_assets"]
        .as_array()
        .and_then(|s| {
            s.iter()
                .filter_map(Value::as_str)
                .find(|s| s.starts_with("mesh/"))
        })
        .ok_or_else(|| format!("a mesh sub-asset in {out}"))?;
    Ok(format!("asset:{id}#{mesh}"))
}

/// One slab's inputs.
#[derive(Debug, Clone)]
struct Slab {
    color: [f32; 4],
    roughness: f32,
    color_texture: Option<String>,
    emissive: [f32; 3],
    emissive_strength: f32,
    emissive_texture: Option<String>,
}

impl Default for Slab {
    fn default() -> Self {
        Self {
            color: [1.0; 4],
            roughness: 0.8,
            color_texture: None,
            emissive: [0.0; 3],
            emissive_strength: 1.0,
            emissive_texture: None,
        }
    }
}

/// Writes and imports `materials/<name>.material.ron`; its ref.
fn material(
    b: &mut SceneBuilder,
    project: &Path,
    name: &str,
    alpha: &str,
    unlit: bool,
    s: &Slab,
) -> Result<String> {
    let texture = |t: &Option<String>| match t {
        Some(t) => format!("Some(\"{t}\")"),
        None => "None".to_owned(),
    };
    let [r, g, bl, a] = s.color;
    let [er, eg, eb] = s.emissive;
    let text = format!(
        "Material(
    alpha_mode: {alpha},
    double_sided: true,
    nodes: {{
        \"surface\": Slab((
            base_color: ({r:?}, {g:?}, {bl:?}, {a:?}),
            base_color_texture: {},
            emissive: ({er:?}, {eg:?}, {eb:?}),
            emissive_strength: {:?},
            emissive_texture: {},
            fuzz: None,
            haze: None,
            metallic: 0.0,
            metallic_roughness_texture: None,
            normal_scale: 1.0,
            normal_texture: None,
            occlusion_strength: 1.0,
            occlusion_texture: None,
            roughness: {:?},
            specular: 0.5,
            subsurface: None,
            thin_film: None,
            transmittance: (0.0, 0.0, 0.0),
        )),
    }},
    root: \"surface\",
    unlit: {unlit},
)
",
        texture(&s.color_texture),
        s.emissive_strength,
        texture(&s.emissive_texture),
        s.roughness,
    );
    let path = format!("materials/{name}.material.ron");
    std::fs::write(project.join(&path), text)?;
    import(b, &path)
}

/// The particles' materials: unlit and emissive (additive emitters), the campfire's unlit smoke
/// and the glass hall's lit smoke (alpha-blended, sorted), and the lit shards. Particles are
/// scene-referred (ADR-0102's 2026-12-01 amendment): an unlit glow shows `color × (1 + strength)`
/// in nits, times the scenes' exposure (EV 4: × 1/19.2), shaped by its texture's alpha.
fn particle_materials(
    b: &mut SceneBuilder,
    project: &Path,
    ids: &mut BTreeMap<&str, String>,
) -> Result<()> {
    let glow = |color: [f32; 3], strength: f32, texture: &Option<String>| Slab {
        color: [color[0], color[1], color[2], 1.0],
        color_texture: texture.clone(),
        emissive: color,
        emissive_strength: strength,
        ..Slab::default()
    };
    let flipbook = Some(ids["flipbook"].clone());
    let puff = Some(ids["smoke_puff"].clone());
    let dot = Some(ids["glow"].clone());
    let made = [
        (
            "flame",
            "Blend",
            true,
            Slab {
                emissive_texture: flipbook.clone(),
                ..glow([1.0, 0.62, 0.25], FLAME, &flipbook)
            },
        ),
        ("ember", "Blend", true, glow([1.0, 0.45, 0.12], EMBER, &dot)),
        ("spark", "Blend", true, glow([1.0, 0.7, 0.3], SPARK, &dot)),
        ("comet", "Blend", true, glow([0.45, 0.7, 1.0], COMET, &None)),
        (
            "comet_head",
            "Blend",
            true,
            glow([0.45, 0.7, 1.0], COMET, &dot),
        ),
        ("mote", "Blend", true, glow([0.7, 0.85, 1.0], MOTE, &dot)),
        (
            "smoke",
            "Blend",
            true,
            Slab {
                color: [0.3, 0.29, 0.28, 0.6],
                color_texture: puff.clone(),
                emissive: [0.3, 0.29, 0.28],
                emissive_strength: SMOKE,
                ..Slab::default()
            },
        ),
        (
            "smoke_lit",
            "Blend",
            false,
            Slab {
                color: [0.85, 0.85, 0.86, 0.6],
                color_texture: puff,
                roughness: 1.0,
                ..Slab::default()
            },
        ),
        (
            "shard",
            "Opaque",
            false,
            Slab {
                color: [0.55, 0.75, 0.95, 1.0],
                roughness: 0.15,
                ..Slab::default()
            },
        ),
    ];
    for (name, alpha, unlit, slab) in made {
        ids.insert(name, material(b, project, name, alpha, unlit, &slab)?);
    }
    Ok(())
}

/// Fills `template`'s `@<name>` markers with asset refs and writes the effect canonically.
fn write_effect(file: &PathBuf, template: &str, ids: &BTreeMap<&str, String>) -> Result<()> {
    let mut text = template.to_owned();
    for (name, id) in ids {
        text = text.replace(&format!("@{name}@"), id);
    }
    let effect =
        concordia_sparx::read_effect(&text).map_err(|d| format!("{}: {d:#?}", file.display()))?;
    std::fs::write(file, concordia_sparx::write_effect(&effect)?)?;
    Ok(())
}

/// Spawns `components` (with a name) as the builder.
fn spawn(b: &mut SceneBuilder, components: Value) -> Result<Value> {
    b.call(
        "entity.spawn",
        json!({"components": components, "actor": ACTOR}),
    )
}

/// A transform at `at`, unrotated and unscaled.
fn at(t: [f32; 3]) -> Value {
    json!({"translation": t, "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]})
}

/// A box of `size` at `at` in `material` (a ref).
fn block(
    b: &mut SceneBuilder,
    name: &str,
    material: &str,
    at: [f32; 3],
    size: [f32; 3],
) -> Result<()> {
    spawn(
        b,
        json!({
            "Name": name,
            "Transform": {"translation": at, "rotation": [0.0, 0.0, 0.0, 1.0], "scale": size},
            "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": material, "cast_shadows": true},
        }),
    )?;
    Ok(())
}

/// An effect entity playing `effect` at `at` with `params` (and more components).
fn effect(
    b: &mut SceneBuilder,
    name: &str,
    effect: &str,
    at_: [f32; 3],
    params: Value,
    seed: Option<u64>,
    extra: Value,
) -> Result<()> {
    let mut components = json!({
        "Name": name,
        "Transform": at(at_),
        "VfxEffect": {"effect": effect, "params": params, "seed": seed},
    });
    if let (Some(c), Some(more)) = (components.as_object_mut(), extra.as_object()) {
        c.extend(more.clone());
    }
    spawn(b, components)?;
    Ok(())
}

/// A shadowed sun along `direction` of `lux`.
fn sun(b: &mut SceneBuilder, direction: Vec3, lux: f32) -> Result<()> {
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, direction.normalize());
    spawn(
        b,
        json!({
            "Name": "Sun",
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
            "DirectionalLight": {"color": [1.0, 0.96, 0.9], "illuminance_lux": lux, "shadows": {
                "cascades": 3, "depth_bias": 0.02, "max_distance": 40.0, "normal_bias": 1.5, "pcf": "X3",
                "resolution": 2048, "split_lambda": 0.75, "stabilize": true}},
        }),
    )?;
    Ok(())
}

/// A night-lit lens: low exposure for fire-lit scenes.
fn night(fov_y: f32) -> Lens {
    Lens {
        exposure_ev100: 4.0,
        fov_y,
        far: 100.0,
    }
}

/// `campfire`: four logs on a stone floor, the fire's light, and the effect bound to it.
fn campfire(b: &mut SceneBuilder, ids: &BTreeMap<&str, String>) -> Result<()> {
    block(
        b,
        "Floor",
        &ids["stone"],
        [0.0, -0.1, 0.0],
        [12.0, 0.2, 12.0],
    )?;
    for (i, (x, z, sx, sz)) in [
        (0.0, -0.35, 1.2, 0.18),
        (0.0, 0.35, 1.2, 0.18),
        (-0.35, 0.0, 0.18, 1.2),
        (0.35, 0.0, 0.18, 1.2),
    ]
    .into_iter()
    .enumerate()
    {
        block(
            b,
            &format!("Log {i}"),
            &ids["wood"],
            [x, 0.09, z],
            [sx, 0.18, sz],
        )?;
    }
    effect(
        b,
        "Fire",
        &ids["campfire"],
        [0.0, 0.05, 0.0],
        json!({"heat": {"Bind": "PointLight/intensity_lumens"}}),
        Some(11),
        json!({"PointLight": {"color": [1.0, 0.62, 0.3], "intensity_lumens": 800.0, "range": 12.0,
            "shadows": {"depth_bias": 1.0, "normal_bias": 1.0, "pcf": "X3"}}}),
    )?;
    b.camera(
        Vec3::new(0.0, 1.6, 4.5),
        Vec3::new(0.0, 0.8, 0.0),
        night(0.9),
    )
}

/// `spark_fountain`: two fountains (depth, SDF) over a stepped floor whose lowest step lies behind
/// the camera, off screen.
fn spark_fountain(b: &mut SceneBuilder, ids: &BTreeMap<&str, String>) -> Result<()> {
    let stone = &ids["stone"];
    block(b, "Dais", stone, [0.0, -0.25, -2.0], [8.0, 0.5, 4.0])?;
    block(b, "Middle step", stone, [0.0, -0.75, 1.0], [8.0, 0.5, 2.0])?;
    block(b, "Low step", stone, [0.0, -1.25, 4.0], [8.0, 0.5, 4.0])?;
    for (name, x, which) in [
        ("Fountain (depth)", -1.6, "sparks_depth"),
        ("Fountain (sdf)", 1.6, "sparks_sdf"),
    ] {
        block(
            b,
            &format!("{name} pedestal"),
            &ids["bronze"],
            [x, 0.3, -1.0],
            [0.4, 0.6, 0.4],
        )?;
        effect(
            b,
            name,
            &ids[which],
            [x, 0.6, -1.0],
            json!({}),
            Some(7),
            json!({}),
        )?;
    }
    // A dim sun: the particles are scene-referred at EV100 4, and a bright floor washes them out.
    sun(b, Vec3::new(0.3, -1.0, -0.4), 40.0)?;
    b.camera(
        Vec3::new(0.0, 2.2, 1.8),
        Vec3::new(0.0, 0.6, -2.5),
        night(1.0),
    )
}

/// `comet_trail`: a comet orbiting the origin at 4 m on its graph, trailing a ribbon.
fn comet_trail(b: &mut SceneBuilder, ids: &BTreeMap<&str, String>) -> Result<()> {
    block(
        b,
        "Floor",
        &ids["stone"],
        [0.0, -0.1, 0.0],
        [16.0, 0.2, 16.0],
    )?;
    effect(
        b,
        "Comet",
        &ids["comet_trail"],
        [4.0, 1.5, 0.0],
        json!({}),
        Some(3),
        json!({"graph.comet_orbit.Vars": {}}),
    )?;
    b.camera(
        Vec3::new(0.0, 7.0, 9.0),
        Vec3::new(0.0, 0.5, 0.0),
        night(0.9),
    )
}

/// `shard_burst`: a bronze plinth whose `shards.Timer` raises a burst of shards every 1.5 s.
fn shard_burst(b: &mut SceneBuilder, ids: &BTreeMap<&str, String>) -> Result<()> {
    block(
        b,
        "Floor",
        &ids["stone"],
        [0.0, -0.1, 0.0],
        [12.0, 0.2, 12.0],
    )?;
    block(
        b,
        "Plinth",
        &ids["bronze"],
        [0.0, 0.4, 0.0],
        [0.6, 0.8, 0.6],
    )?;
    effect(
        b,
        "Shard source",
        &ids["shard_burst"],
        [0.0, 0.8, 0.0],
        json!({}),
        Some(5),
        json!({"shards.Timer": {"every": 1.5, "elapsed": 0.0, "emitter": "shards", "count": 24}}),
    )?;
    sun(b, Vec3::new(0.4, -1.0, -0.3), 20_000.0)?;
    b.camera(
        Vec3::new(0.0, 2.5, 6.0),
        Vec3::new(0.0, 1.0, 0.0),
        Lens {
            exposure_ev100: 10.0,
            fov_y: 0.9,
            far: 100.0,
        },
    )
}

/// `million_motes`: the throughput scene, a dark floor under a 32 × 16 × 32 m cloud of motes.
fn million_motes(b: &mut SceneBuilder, ids: &BTreeMap<&str, String>) -> Result<()> {
    block(
        b,
        "Floor",
        &ids["stone"],
        [0.0, -0.1, 0.0],
        [48.0, 0.2, 48.0],
    )?;
    effect(
        b,
        "Motes",
        &ids["million_motes"],
        [0.0, 0.0, 0.0],
        json!({}),
        Some(1),
        json!({}),
    )?;
    b.camera(
        Vec3::new(0.0, 9.0, 30.0),
        Vec3::new(0.0, 7.0, 0.0),
        night(1.0),
    )
}

/// `brazier_hall`: 16 × 8 bronze braziers 3 m apart, each burning a campfire, from an isometric
/// orthographic camera.
fn brazier_hall(b: &mut SceneBuilder, ids: &BTreeMap<&str, String>) -> Result<()> {
    block(
        b,
        "Floor",
        &ids["stone"],
        [0.0, -0.1, 0.0],
        [52.0, 0.2, 28.0],
    )?;
    let (columns, rows) = (16, BRAZIERS / 16);
    for i in 0..BRAZIERS {
        let (c, r) = ((i % columns) as f32, (i / columns) as f32);
        let x = (c - (columns as f32 - 1.0) / 2.0) * 3.0;
        let z = (r - (rows as f32 - 1.0) / 2.0) * 3.0;
        block(
            b,
            &format!("Brazier {i}"),
            &ids["bronze"],
            [x, 0.4, z],
            [0.7, 0.8, 0.7],
        )?;
        let heat = 600.0 + (i % 5) as f32 * 100.0;
        effect(
            b,
            &format!("Brazier fire {i}"),
            &ids["campfire"],
            [x, 0.8, z],
            json!({"heat": {"Lit": {"F32": heat}}}),
            None,
            json!({}),
        )?;
    }
    // A dim hall: the braziers' flames are scene-referred at EV100 4 and wash out over a bright floor.
    sun(b, Vec3::new(0.2, -1.0, 0.1), 30.0)?;
    let eye = Vec3::new(-28.0, 28.0, 28.0);
    let view = concordia_render::View {
        eye,
        target: Vec3::ZERO,
        projection: concordia_render::Projection::default(),
    };
    let (_, rotation, _) = view.world_matrix()?.to_scale_rotation_translation();
    spawn(
        b,
        json!({
            "Name": "Camera",
            "Transform": {"translation": eye.to_array(), "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
            "Camera": {"clear": [0.0, 0.0, 0.0, 1.0], "exposure_ev100": 4.0, "msaa": "X4", "priority": 0,
                "projection": {"Orthographic": {"height": 30.0, "near": 0.1, "far": 150.0}}, "tonemap": "AgX"},
        }),
    )?;
    Ok(())
}

/// `glass_and_fog`: a closed 10 × 5 × 10 m hall filled with fog; a lit smoke column rises between
/// two glass panels, the sun falls through a roof opening, and a beam shades the column's upper
/// half.
fn glass_and_fog(b: &mut SceneBuilder, ids: &BTreeMap<&str, String>) -> Result<()> {
    let plaster = &ids["plaster"];
    block(
        b,
        "Floor",
        &ids["stone"],
        [0.0, -0.15, 0.0],
        [10.6, 0.3, 10.6],
    )?;
    block(
        b,
        "North wall",
        plaster,
        [0.0, 2.5, -5.15],
        [10.6, 5.0, 0.3],
    )?;
    block(b, "South wall", plaster, [0.0, 2.5, 5.15], [10.6, 5.0, 0.3])?;
    block(b, "West wall", plaster, [-5.15, 2.5, 0.0], [0.3, 5.0, 10.0])?;
    block(b, "East wall", plaster, [5.15, 2.5, 0.0], [0.3, 5.0, 10.0])?;
    block(b, "Roof west", plaster, [-3.0, 5.15, 0.0], [4.6, 0.3, 10.6])?;
    block(b, "Roof east", plaster, [3.0, 5.15, 0.0], [4.6, 0.3, 10.6])?;
    block(b, "Roof north", plaster, [0.0, 5.15, -3.4], [1.4, 0.3, 3.8])?;
    block(b, "Roof south", plaster, [0.0, 5.15, 3.4], [1.4, 0.3, 3.8])?;
    block(b, "Beam", &ids["wood"], [0.0, 4.6, 0.0], [1.4, 0.3, 0.5])?;
    block(
        b,
        "Glass near",
        &ids["glass"],
        [0.0, 1.5, 1.2],
        [2.4, 3.0, 0.04],
    )?;
    block(
        b,
        "Glass far",
        &ids["glass"],
        [0.0, 1.5, -1.2],
        [2.4, 3.0, 0.04],
    )?;
    effect(
        b,
        "Smoke column",
        &ids["smoke_column"],
        [0.0, 0.0, 0.0],
        json!({}),
        Some(9),
        json!({}),
    )?;
    spawn(
        b,
        json!({
            "Name": "Fog",
            "Fog": {"density": 0.05, "albedo": [0.9, 0.9, 0.9], "anisotropy": 0.3,
                "height_falloff": 0.0, "base_height": 0.0},
        }),
    )?;
    sun(b, Vec3::new(0.0, -1.0, -0.12), 100_000.0)?;
    b.camera(
        Vec3::new(0.6, 1.7, 4.6),
        Vec3::new(0.0, 1.8, 0.0),
        Lens {
            exposure_ev100: 10.0,
            fov_y: 1.0,
            far: 50.0,
        },
    )
}

/// The seven effects as templates (`@<name>@`: an asset ref filled by [`write_effect`]).
const EFFECT_TEMPLATES: [(&str, &str); 7] = [
    (
        "campfire",
        r#"// The campfire (M11 gate): flipbook flames (unlit, additive), embers in curl noise and
// sorted soft smoke. `heat` is the fire's light in lumens; scenes bind it to their `PointLight`.
Effect(version: 1, params: { "heat": F32(800.0) }, emitters: {
  "flames": (capacity: 512, bounds: (min: (-0.8, 0.0, -0.8), max: (0.8, 2.5, 0.8)),
    spawn: [Rate(per_second: Param(name: "heat", scale: 0.08))],
    attributes: { "frame": U32 },
    spawn_stack: [
      (module: "builtin:vfx-module/spawn_cone", args: { "apex": Lit(Float3((0.0, 0.05, 0.0))), "angle": Lit(F32(0.35)), "height": Lit(F32(0.25)) }),
      (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(0.5)), "longest": Lit(F32(0.9)) }),
      (module: "builtin:vfx-module/init_velocity_cone", args: { "angle": Lit(F32(0.25)), "slowest": Lit(F32(0.4)), "fastest": Param(name: "heat", scale: 0.0015) }),
    ],
    update_stack: [
      (module: "builtin:vfx-module/gravity", args: { "acceleration": Lit(Float3((0.0, 1.8, 0.0))) }),
      (module: "builtin:vfx-module/drag", args: { "coefficient": Lit(F32(1.2)) }),
      (module: "builtin:vfx-module/color_over_life", args: { "start": Lit(Float4((1.0, 0.85, 0.5, 1.0))), "end": Lit(Float4((0.9, 0.25, 0.05, 0.0))) }),
      (module: "builtin:vfx-module/size_over_life", args: { "start": Lit(Float2((0.35, 0.5))), "end": Lit(Float2((0.1, 0.2))) }),
      (module: "builtin:vfx-module/flipbook_frame", args: { "frames": Lit(U32(16)) }),
      (module: "builtin:vfx-module/kill_by_age", args: {}),
    ],
    renderers: [Sprite(material: "@flame@", blend: Additive, lighting: Unlit, facing: Camera, sort: None, flipbook: Some((columns: 4, rows: 4)))]),
  "embers": (capacity: 1024, bounds: (min: (-2.0, 0.0, -2.0), max: (2.0, 6.0, 2.0)),
    spawn: [Rate(per_second: Param(name: "heat", scale: 0.025))],
    spawn_stack: [
      (module: "builtin:vfx-module/spawn_sphere", args: { "center": Lit(Float3((0.0, 0.3, 0.0))), "radius": Lit(F32(0.3)) }),
      (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(1.5)), "longest": Random(min: F32(2.5), max: F32(3.5)) }),
      (module: "builtin:vfx-module/init_velocity_cone", args: { "angle": Lit(F32(0.4)), "slowest": Lit(F32(0.8)), "fastest": Lit(F32(2.0)) }),
    ],
    update_stack: [
      (module: "builtin:vfx-module/gravity", args: { "acceleration": Lit(Float3((0.0, 0.6, 0.0))) }),
      (module: "builtin:vfx-module/curl_noise_force", args: { "strength": Lit(F32(1.5)), "frequency": Lit(F32(0.8)), "scroll": Lit(Float3((0.0, 0.6, 0.0))) }),
      (module: "builtin:vfx-module/drag", args: { "coefficient": Lit(F32(0.6)) }),
      (module: "builtin:vfx-module/color_over_life", args: { "start": Lit(Float4((1.0, 0.6, 0.2, 1.0))), "end": Lit(Float4((0.6, 0.1, 0.0, 0.0))) }),
      (module: "builtin:vfx-module/size_over_life", args: { "start": Lit(Float2((0.03, 0.03))), "end": Lit(Float2((0.01, 0.01))) }),
      (module: "builtin:vfx-module/kill_by_age", args: {}),
    ],
    renderers: [Sprite(material: "@ember@", blend: Additive, lighting: Unlit, facing: Velocity, sort: None)]),
  "smoke": (capacity: 512, bounds: (min: (-3.0, 0.0, -3.0), max: (3.0, 8.0, 3.0)),
    spawn: [Rate(per_second: Param(name: "heat", scale: 0.015))],
    spawn_stack: [
      (module: "builtin:vfx-module/spawn_sphere", args: { "center": Lit(Float3((0.0, 1.2, 0.0))), "radius": Lit(F32(0.25)) }),
      (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(3.0)), "longest": Lit(F32(4.5)) }),
      (module: "builtin:vfx-module/init_velocity_cone", args: { "angle": Lit(F32(0.3)), "slowest": Lit(F32(0.5)), "fastest": Lit(F32(0.9)) }),
    ],
    update_stack: [
      (module: "builtin:vfx-module/gravity", args: { "acceleration": Lit(Float3((0.0, 0.4, 0.0))) }),
      (module: "builtin:vfx-module/curl_noise_force", args: { "strength": Lit(F32(0.6)), "frequency": Lit(F32(0.4)) }),
      (module: "builtin:vfx-module/drag", args: { "coefficient": Lit(F32(0.8)) }),
      (module: "builtin:vfx-module/color_over_life", args: { "start": Lit(Float4((0.25, 0.24, 0.23, 0.5))), "end": Lit(Float4((0.4, 0.4, 0.4, 0.0))) }),
      (module: "builtin:vfx-module/size_over_life", args: { "start": Lit(Float2((0.4, 0.4))), "end": Lit(Float2((1.6, 1.6))) }),
      (module: "builtin:vfx-module/kill_by_age", args: {}),
    ],
    renderers: [Sprite(material: "@smoke@", blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: ViewDepth, soft_fade: Some(0.3))]),
})"#,
    ),
    (
        "comet_trail",
        r#"// The comet trail (M11 gate): a ribbon of points spawned per metre the comet travels, and a
// glowing head.
Effect(version: 1, emitters: {
  "trail": (capacity: 4096, bounds: (min: (-6.0, 0.0, -6.0), max: (6.0, 3.0, 6.0)),
    spawn: [PerDistance(per_metre: Lit(F32(20.0)))],
    spawn_stack: [
      (module: "builtin:vfx-module/spawn_point", args: {}),
      (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(1.2)), "longest": Lit(F32(1.2)) }),
      (module: "builtin:vfx-module/inherit_velocity", args: { "factor": Lit(F32(0.1)) }),
    ],
    update_stack: [
      (module: "builtin:vfx-module/drag", args: { "coefficient": Lit(F32(2.0)) }),
      (module: "builtin:vfx-module/color_over_life", args: { "start": Lit(Float4((0.6, 0.8, 1.0, 1.0))), "end": Lit(Float4((0.1, 0.2, 0.6, 0.0))) }),
      (module: "builtin:vfx-module/size_over_life", args: { "start": Lit(Float2((0.25, 0.25))), "end": Lit(Float2((0.02, 0.02))) }),
      (module: "builtin:vfx-module/kill_by_age", args: {}),
    ],
    renderers: [Ribbon(material: "@comet@", blend: Additive, lighting: Unlit, uv: Stretch, facing: Camera, max_segments: 4096, max_gap: 0.5)]),
  "head": (capacity: 256, bounds: (min: (-6.0, 0.0, -6.0), max: (6.0, 3.0, 6.0)),
    spawn: [Rate(per_second: Lit(F32(40.0)))],
    spawn_stack: [
      (module: "builtin:vfx-module/spawn_sphere", args: { "radius": Lit(F32(0.08)) }),
      (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(0.2)), "longest": Lit(F32(0.4)) }),
    ],
    update_stack: [
      (module: "builtin:vfx-module/size_over_life", args: { "start": Lit(Float2((0.4, 0.4))), "end": Lit(Float2((0.1, 0.1))) }),
      (module: "builtin:vfx-module/kill_by_age", args: {}),
    ],
    renderers: [Sprite(material: "@comet_head@", blend: Additive, lighting: Unlit, facing: Camera, sort: None)]),
})"#,
    ),
    (
        "million_motes",
        r#"// A million motes (M11 gate, the throughput scene): one pool of 1,000,000, filled at once and
// refilled as motes die (about 130,000 a second), under gravity, drag and curl noise.
Effect(version: 1, emitters: {
  "motes": (capacity: 1000000, bounds: (min: (-20.0, -2.0, -20.0), max: (20.0, 22.0, 20.0)),
    spawn: [Burst(at: 0.0, count: 1000000), Rate(per_second: Lit(F32(130000.0)))],
    spawn_stack: [
      (module: "builtin:vfx-module/spawn_box", args: { "center": Lit(Float3((0.0, 8.0, 0.0))), "extent": Lit(Float3((16.0, 8.0, 16.0))) }),
      (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(5.0)), "longest": Lit(F32(10.0)) }),
    ],
    update_stack: [
      (module: "builtin:vfx-module/gravity", args: { "acceleration": Lit(Float3((0.0, -0.3, 0.0))) }),
      (module: "builtin:vfx-module/curl_noise_force", args: { "strength": Lit(F32(0.8)), "frequency": Lit(F32(0.15)), "scroll": Lit(Float3((0.1, 0.2, 0.0))) }),
      (module: "builtin:vfx-module/drag", args: { "coefficient": Lit(F32(0.5)) }),
      (module: "builtin:vfx-module/kill_in_box", args: { "center": Lit(Float3((0.0, 8.0, 0.0))), "extent": Lit(Float3((20.0, 12.0, 20.0))), "invert": Lit(U32(1)) }),
      (module: "builtin:vfx-module/kill_by_age", args: {}),
    ],
    renderers: [Sprite(material: "@mote@", blend: Additive, lighting: Unlit, facing: Camera, sort: None)]),
})"#,
    ),
    (
        "shard_burst",
        r#"// The shard burst (M11 gate): no spawn rules; every shard comes from a `VfxBurst` on the
// `shards` emitter. Mesh particles tumbling and bouncing on the floor.
Effect(version: 1, emitters: {
  "shards": (capacity: 512, bounds: (min: (-5.0, -0.5, -5.0), max: (5.0, 5.0, 5.0)),
    spawn: [],
    spawn_stack: [
      (module: "builtin:vfx-module/spawn_sphere", args: { "radius": Lit(F32(0.15)) }),
      (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(2.0)), "longest": Lit(F32(2.5)) }),
      (module: "builtin:vfx-module/init_velocity_cone", args: { "angle": Lit(F32(0.9)), "slowest": Lit(F32(3.0)), "fastest": Lit(F32(6.0)) }),
      (module: "builtin:vfx-module/init_rotation", args: {}),
    ],
    update_stack: [
      (module: "builtin:vfx-module/gravity", args: {}),
      (module: "builtin:vfx-module/drag", args: { "coefficient": Lit(F32(0.3)) }),
      (module: "builtin:vfx-module/rotate", args: { "rate": Random(min: F32(-8.0), max: F32(8.0)) }),
      (module: "builtin:vfx-module/collide_plane", args: { "origin": Lit(Float3((0.0, 0.0, 0.0))), "restitution": Lit(F32(0.3)), "friction": Lit(F32(0.4)) }),
      (module: "builtin:vfx-module/kill_by_age", args: {}),
    ],
    renderers: [Mesh(mesh: "@shard_mesh@", material: Some("@shard@"), lighting: Lit, orient: Rotation, sort: None)]),
})"#,
    ),
    (
        "smoke_column",
        r#"// The glass hall's smoke column (M11 gate): lit, alpha-blended and sorted, so it takes the
// sun's shadow, the lighting volume's bounce light and the fog.
Effect(version: 1, emitters: {
  "column": (capacity: 2048, bounds: (min: (-2.0, 0.0, -2.0), max: (2.0, 5.0, 2.0)),
    spawn: [Rate(per_second: Lit(F32(60.0)))],
    spawn_stack: [
      (module: "builtin:vfx-module/spawn_box", args: { "center": Lit(Float3((0.0, 0.1, 0.0))), "extent": Lit(Float3((0.3, 0.05, 0.3))) }),
      (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(4.0)), "longest": Lit(F32(5.0)) }),
      (module: "builtin:vfx-module/init_velocity_cone", args: { "angle": Lit(F32(0.2)), "slowest": Lit(F32(0.6)), "fastest": Lit(F32(1.0)) }),
    ],
    update_stack: [
      (module: "builtin:vfx-module/gravity", args: { "acceleration": Lit(Float3((0.0, 0.3, 0.0))) }),
      (module: "builtin:vfx-module/curl_noise_force", args: { "strength": Lit(F32(0.5)), "frequency": Lit(F32(0.6)), "scroll": Lit(Float3((0.0, 0.5, 0.0))) }),
      (module: "builtin:vfx-module/drag", args: { "coefficient": Lit(F32(0.5)) }),
      (module: "builtin:vfx-module/color_over_life", args: { "start": Lit(Float4((0.8, 0.8, 0.82, 0.6))), "end": Lit(Float4((0.9, 0.9, 0.9, 0.0))) }),
      (module: "builtin:vfx-module/size_over_life", args: { "start": Lit(Float2((0.3, 0.3))), "end": Lit(Float2((1.2, 1.2))) }),
      (module: "builtin:vfx-module/kill_by_age", args: {}),
    ],
    renderers: [Sprite(material: "@smoke_lit@", blend: PremultipliedAlpha, lighting: Lit, facing: Camera, sort: ViewDepth, soft_fade: Some(0.3))]),
})"#,
    ),
    ("sparks_depth", SPARKS_DEPTH),
    ("sparks_sdf", SPARKS_SDF),
];

/// The spark fountain through `scene_depth`.
const SPARKS_DEPTH: &str = r#"// The spark fountain (M11 gate) colliding through `scene_depth`: it bounces only where last
// frame's depth sees the floor.
Effect(version: 1, params: { "heat": F32(1.0) }, emitters: {
  "sparks": (capacity: 2048, bounds: (min: (-4.0, -2.0, -2.0), max: (4.0, 4.0, 7.0)),
    spawn: [Rate(per_second: Param(name: "heat", scale: 150.0)), Burst(at: 0.0, count: 200), Burst(at: 1.5, count: 200), Burst(at: 3.0, count: 200)],
    spawn_stack: [
      (module: "builtin:vfx-module/spawn_point", args: {}),
      (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(2.0)), "longest": Lit(F32(3.0)) }),
      (module: "builtin:vfx-module/init_velocity_cone", args: { "direction": Lit(Float3((0.0, 1.0, 1.2))), "angle": Lit(F32(0.3)), "slowest": Lit(F32(4.0)), "fastest": Lit(F32(6.0)) }),
    ],
    update_stack: [
      (module: "builtin:vfx-module/gravity", args: {}),
      (module: "builtin:vfx-module/collide_depth", args: { "restitution": Lit(F32(0.45)), "friction": Lit(F32(0.2)), "thickness": Lit(F32(0.3)) }),
      (module: "builtin:vfx-module/color_over_life", args: { "end": Curve("0.0: (1.0, 0.85, 0.4, 1.0), 0.5: (1.0, 0.4, 0.05, 1.0), 1.0: (0.3, 0.05, 0.0, 0.0)") }),
      (module: "builtin:vfx-module/kill_by_age", args: {}),
    ],
    renderers: [Sprite(material: "@spark@", blend: Additive, lighting: Unlit, facing: Velocity, sort: None)]),
})"#;

/// The spark fountain through `scene_sdf` (V7).
const SPARKS_SDF: &str = r#"// The spark fountain (M11 gate) colliding through `scene_sdf` (V7): it bounces off the
// global distance field, so also off the step behind the camera.
Effect(version: 1, params: { "heat": F32(1.0) }, emitters: {
  "sparks": (capacity: 2048, bounds: (min: (-4.0, -2.0, -2.0), max: (4.0, 4.0, 7.0)),
    spawn: [Rate(per_second: Param(name: "heat", scale: 150.0)), Burst(at: 0.0, count: 200), Burst(at: 1.5, count: 200), Burst(at: 3.0, count: 200)],
    spawn_stack: [
      (module: "builtin:vfx-module/spawn_point", args: {}),
      (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(2.0)), "longest": Lit(F32(3.0)) }),
      (module: "builtin:vfx-module/init_velocity_cone", args: { "direction": Lit(Float3((0.0, 1.0, 1.2))), "angle": Lit(F32(0.3)), "slowest": Lit(F32(4.0)), "fastest": Lit(F32(6.0)) }),
    ],
    update_stack: [
      (module: "builtin:vfx-module/gravity", args: {}),
      (module: "builtin:vfx-module/collide_sdf", args: { "restitution": Lit(F32(0.45)), "friction": Lit(F32(0.2)), "radius": Lit(F32(0.02)) }),
      (module: "builtin:vfx-module/color_over_life", args: { "end": Curve("0.0: (1.0, 0.85, 0.4, 1.0), 0.5: (1.0, 0.4, 0.05, 1.0), 1.0: (0.3, 0.05, 0.0, 0.0)") }),
      (module: "builtin:vfx-module/kill_by_age", args: {}),
    ],
    renderers: [Sprite(material: "@spark@", blend: Additive, lighting: Unlit, facing: Velocity, sort: None)]),
})"#;
