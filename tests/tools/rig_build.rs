//! Builds M12's gate content (`examples/m12-rig`, step 12.0a) through the Engine API as
//! `tool:rig-builder`: the four characters (`concordia_tests::rig_fixtures`, written as `.glb`
//! and imported), the floor materials and the five scenes, each with a camera and a sun and no
//! rigs yet (later steps add them).
//! - `mannequin`: the biped, idling, on a floor.
//! - `strider`: the four-legged walker before a stepped floor of static colliders.
//! - `reed`: the stalk on a floor.
//! - `crane`: the arm on a floor.
//! - `crowd`: 1,000 walking mannequins on a 25 × 40 grid, each a single skinned entity (no bone
//!   entities: skeletons come from the model, so the file stays about 1 MB).
//!
//! Our own work (CC0-1.0). `just rig-build` (from the repository root); every file is written anew,
//! keeping existing asset ids (their sidecars).

use std::f32::consts::FRAC_PI_4;

use concordia_core::math::{Quat, Vec3};
use concordia_tests::rig_fixtures::{self, CHARACTERS};
use concordia_tests::scene_build::{Lens, Result, SceneBuilder, Slab};
use serde_json::{Value, json};

const ACTOR: &str = "tool:rig-builder";

/// Crowd grid: rows × columns, spacing (m).
const CROWD: (u32, u32, f32) = (25, 40, 1.2);

fn main() -> Result<()> {
    let project = rig_fixtures::project();
    rig_fixtures::write_all(&project)?;
    let mut b = SceneBuilder::open(&project, ACTOR, "rig-build")?;
    for (character, _) in rig_fixtures::characters() {
        b.import(&format!("{CHARACTERS}/{}.glb", character.name))?;
    }
    for (name, color) in [
        ("floor", [0.42, 0.42, 0.4, 1.0]),
        ("step", [0.5, 0.46, 0.4, 1.0]),
    ] {
        let slab = Slab {
            color,
            roughness: 0.85,
            ..Slab::default()
        };
        b.write_material(name, "Opaque", false, &slab)?;
    }
    mannequin(&mut b)?;
    strider(&mut b)?;
    single(
        &mut b,
        "reed",
        "Reed",
        (Vec3::new(2.5, 2.0, 4.5), Vec3::new(0.0, 1.5, 0.0)),
    )?;
    single(
        &mut b,
        "crane",
        "Crane",
        (Vec3::new(3.0, 2.0, 3.5), Vec3::new(0.0, 0.7, 0.6)),
    )?;
    crowd(&mut b)?;
    Ok(())
}

/// The asset ref of character `name`'s model.
fn model(b: &mut SceneBuilder, name: &str) -> Result<String> {
    b.import(&format!("{CHARACTERS}/{name}.glb"))
}

/// A fresh scene with a floor of `size` (m), a sun and a camera on `view` (eye, target).
fn stage(
    b: &mut SceneBuilder,
    file: &str,
    name: &str,
    size: f32,
    view: (Vec3, Vec3),
) -> Result<()> {
    b.fresh(&format!("scenes/{file}.scene.ron"), name)?;
    b.block("Floor", "floor", [0.0, -0.05, 0.0], [size, 0.1, size])?;
    sun_and_camera(b, view)
}

/// A sun from above and behind the camera's left, and the camera on `view` (eye, target).
fn sun_and_camera(b: &mut SceneBuilder, view: (Vec3, Vec3)) -> Result<()> {
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(-0.4, -1.0, -0.6).normalize());
    spawn(
        b,
        json!({
            "Name": "Sun",
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
            "DirectionalLight": {"color": [1.0, 0.97, 0.92], "illuminance_lux": 20000.0},
        }),
    )?;
    b.camera(
        view.0,
        view.1,
        Lens {
            exposure_ev100: 13.0,
            fov_y: FRAC_PI_4,
            far: 200.0,
        },
    )
}

fn spawn(b: &mut SceneBuilder, components: Value) -> Result<Value> {
    let actor = b.actor().to_owned();
    b.call(
        "entity.spawn",
        json!({"components": components, "actor": actor}),
    )
}

/// Instantiates `name`'s prefab at `at`; its topmost skinned entity.
fn place(b: &mut SceneBuilder, name: &str, at: [f32; 3]) -> Result<Value> {
    let asset = model(b, name)?;
    let actor = b.actor().to_owned();
    let made = b.call(
        "prefab.instantiate",
        json!({"asset": asset, "translation": at, "actor": actor}),
    )?;
    for e in made["entities"].as_array().ok_or("entities")?.clone() {
        let got = b.call("entity.get", json!({"id": e}))?;
        if got["components"].get("Skinned").is_some() {
            return Ok(e);
        }
    }
    Err(format!("{name}: no skinned entity").into())
}

/// The mannequin, idling.
fn mannequin(b: &mut SceneBuilder) -> Result<()> {
    let view = (Vec3::new(2.0, 1.6, 3.4), Vec3::new(0.0, 1.0, 0.0));
    stage(b, "mannequin", "Mannequin", 12.0, view)?;
    let body = place(b, "mannequin", [0.0, 0.0, 0.0])?;
    let clip = format!("{}#clip/idle", model(b, "mannequin")?);
    let actor = b.actor().to_owned();
    b.call(
        "component.set",
        json!({"entity": body, "component": "AnimPlayer", "value": {"clip": clip}, "actor": actor}),
    )?;
    b.save()
}

/// A static box collider of `size` centred at `at`, drawn with `material`.
fn solid(
    b: &mut SceneBuilder,
    name: &str,
    material: &str,
    at: [f32; 3],
    size: [f32; 3],
) -> Result<()> {
    let material = b.material(material);
    spawn(
        b,
        json!({
            "Name": name,
            "Transform": {"translation": at, "rotation": [0.0, 0.0, 0.0, 1.0], "scale": size},
            "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": material, "cast_shadows": true},
            "Collider": {"is_sensor": false, "layer": 0, "offset": [0.0, 0.0, 0.0],
                "shape": {"Box": {"half_extents": [0.5, 0.5, 0.5]}}},
            "RigidBody": {"angular_damping": 0.05, "ccd": false, "friction": 0.8, "gravity_scale": 1.0,
                "kind": "Static", "linear_damping": 0.05, "mass": null, "restitution": 0.0},
        }),
    )?;
    Ok(())
}

/// The strider before four steps of 8 cm, every surface a static collider.
fn strider(b: &mut SceneBuilder) -> Result<()> {
    let view = (Vec3::new(4.5, 2.6, 4.5), Vec3::new(0.0, 0.3, 1.0));
    b.fresh("scenes/strider.scene.ron", "Strider")?;
    solid(b, "Ground", "floor", [0.0, -0.05, 0.0], [16.0, 0.1, 16.0])?;
    for k in 1..=4u8 {
        let height = 0.08 * f32::from(k);
        let z = 0.8 * f32::from(k);
        solid(
            b,
            &format!("Step {k}"),
            "step",
            [0.0, height / 2.0, z + 2.0],
            [3.0, height, 0.8],
        )?;
    }
    sun_and_camera(b, view)?;
    place(b, "strider", [0.0, 0.0, 0.0])?;
    b.save()
}

/// A character alone on a floor.
fn single(b: &mut SceneBuilder, name: &str, title: &str, view: (Vec3, Vec3)) -> Result<()> {
    stage(b, name, title, 12.0, view)?;
    place(b, name, [0.0, 0.0, 0.0])?;
    b.save()
}

/// 1,000 mannequins walking in place, phases staggered by a fixed pattern.
fn crowd(b: &mut SceneBuilder) -> Result<()> {
    let (rows, columns, spacing) = CROWD;
    let view = (Vec3::new(0.0, 22.0, 34.0), Vec3::new(0.0, 0.0, 0.0));
    stage(b, "crowd", "Crowd", 60.0, view)?;
    let asset = model(b, "mannequin")?;
    let duration = rig_fixtures::WALK_FRAMES as f32 / rig_fixtures::WALK_FPS as f32;
    for r in 0..rows {
        for c in 0..columns {
            let i = r * columns + c;
            let x = (c as f32 - (columns - 1) as f32 / 2.0) * spacing;
            let z = (r as f32 - (rows - 1) as f32 / 2.0) * spacing;
            spawn(
                b,
                json!({
                    "Name": format!("Mannequin {i:04}"),
                    "Transform": {"translation": [x, 0.0, z], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                    "MeshRenderer": {"mesh": format!("{asset}#mesh/mesh/0"), "material": format!("{asset}#material/mannequin"), "cast_shadows": true},
                    "Skinned": {"skin": format!("{asset}#skin/0")},
                    "AnimPlayer": {"clip": format!("{asset}#clip/walk"), "time": (i * 7 % 48) as f32 / 48.0 * duration, "speed": 1.0, "looping": true},
                }),
            )?;
        }
    }
    b.save()
}
