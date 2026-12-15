//! Renderers: sprites (with flipbook cells and facing), meshes and ribbon trails, plus what
//! every renderer shares (its material and draw order).

use concordia_interchange::{IxAlphaMode, IxMeshPose, IxTrail, Severity};
use glam::{DQuat, DVec3};

use super::draft::Draft;
use super::keys;
use super::modules::euler;
use super::part::Part;
use crate::map::mappers::data_mesh;
use crate::map::view::{MappedNode, SpriteTexture};

/// Reads the renderer `r` into `d`.
pub(super) fn renderer(mut r: Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    shared(&mut r, d);
    match r.kind().as_str() {
        "sprite_renderer" => sprite(&mut r, d, out),
        "mesh_renderer" => mesh(&mut r, d, out),
        "ribbon_renderer" => ribbon(&mut r, d, out),
        other => {
            let why = format!("renderer {other} has no Sparx mapping; particles draw as sprites");
            r.note(out, Severity::Approximated, "script", why.clone());
            return r.finish(out, &why);
        }
    }
    r.finish(out, "the renderer has no such property to map");
}

/// The custom material and draw order every renderer has.
fn shared(r: &mut Part<'_>, d: &mut Draft) {
    if let Some(m) = r.sub("custom_material") {
        d.p.material = Some(m.res.id());
        d.custom_material = true;
    }
    d.param_defaults = r.v2("dynamic_param_defaults", [0.0; 2]);
    d.p.sort_order = r.i("sort_order", 0).clamp(-128, 127) as i32;
}

/// A texture with no custom material: the engine's textured sprite material draws it.
fn texture(r: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    r.consider(&["texture_srgb"]);
    if !r.has("texture") || d.p.material.is_some() {
        return;
    }
    let path = r.res.get("texture").and_then(|v| r.res.external_path(v));
    match path {
        Some(path) => {
            let t = SpriteTexture::of(path);
            d.p.material = Some(t.id.clone());
            out.sprite_textures.push(t);
        }
        None => r.note(
            out,
            Severity::Approximated,
            "texture",
            "an embedded renderer texture is not an image file; sprites use the default material",
        ),
    }
}

/// Unshaded drawing and the emission energy scaling the colour.
fn shading(r: &mut Part<'_>, d: &mut Draft) {
    d.p.unlit = Some(r.b("unshaded", true));
    let energy = r.f("emission_energy", 1.0);
    if (energy - 1.0).abs() > 1e-6 {
        d.colors.push(keys::constant([energy, energy, energy, 1.0]));
    }
}

fn sprite(r: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    texture(r, d, out);
    shading(r, d);
    d.grid = [r.i("h_frames", 1), r.i("v_frames", 1)].map(|n| n.clamp(1, 256) as u32);
    r.consider(&[
        "loop_frames",
        "procedural_falloff",
        "alignment_vector",
        "facing_vector",
    ]);
    d.p.blend = Some(match r.i("blend_mode", 0) {
        1 => IxAlphaMode::Blend,
        _ => IxAlphaMode::Additive,
    });
    match r.i("facing", 0) {
        1 => d.p.align_velocity = true,
        2 => {
            let up = or(r.v3("alignment_vector", UP), UP);
            let normal = or(r.v3("facing_vector", BACK), BACK);
            d.p.facing_custom = Some([up, normal]);
        }
        3 => d.p.facing_axis = Some(or(r.v3("alignment_vector", UP), UP)),
        _ => {}
    }
    let pivot = r.v2("pivot", [0.5; 2]);
    d.p.pivot = (pivot != [0.5; 2]).then_some(pivot);
    d.p.soft_fade = r.f("soft_particle_distance", 0.0).max(0.0);
}

/// A trail through the emitter's particles (a Sparx ribbon per source particle when it spawns
/// at another emitter's): its points live `trail_lifetime`, its width follows `width_curve`
/// over their age, `sections` is the most segments drawn.
fn ribbon(r: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    texture(r, d, out);
    shading(r, d);
    d.p.blend = Some(match r.i("blend_mode", 0) {
        1 => IxAlphaMode::Blend,
        _ => IxAlphaMode::Additive,
    });
    let life = r.f("trail_lifetime", 0.0);
    if life > 0.0 {
        d.p.lifetime = life;
        d.p.lifetime_randomness = 0.0;
    }
    let width = r.curve("width_curve", out);
    if !width.is_empty() {
        d.sizes
            .push(keys::spread(&width, [true, true, true, false]));
    }
    let sections = r.i("sections", 32).clamp(1, 65536) as u32;
    let segments = r.i("section_segments", 1).clamp(1, 64) as u32;
    let axis = match r.i("facing", 0) {
        0 => None,
        _ => Some(or(r.v3("alignment_vector", UP), UP)),
    };
    r.consider(&["alignment_vector"]);
    d.p.trail = Some(IxTrail {
        segments: sections * segments,
        axis,
    });
}

fn mesh(r: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    texture(r, d, out);
    shading(r, d);
    r.consider(&["spin_axis", "double_sided"]);
    match r.sub("mesh") {
        Some(m) => match data_mesh(&m.res, out) {
            Some(drawn) => d.p.mesh = Some(drawn.mesh),
            None => unread_mesh(r, out),
        },
        None => unread_mesh(r, out),
    }
    d.p.blend = Some(match r.i("blend_mode", 1) {
        0 => IxAlphaMode::Opaque,
        2 => IxAlphaMode::Blend,
        _ => IxAlphaMode::Additive,
    });
    let facing = r.i("facing", 0);
    d.p.align_velocity = facing == 1;
    if r.f("velocity_stretch", 0.0) > 0.0 {
        r.note(
            out,
            Severity::Approximated,
            "velocity_stretch",
            "Sparx mesh particles don't stretch along their velocity",
        );
    }
    let turn = euler(r.v3("mesh_rotation_degrees", [0.0; 3]));
    let scale = r.v3("mesh_scale", [1.0; 3]);
    let axis = DVec3::from_array(or(r.v3("spin_axis", BACK), BACK)).normalize();
    // Sparx turns a mesh's +Y along the velocity; the addon its -Z, so +90° about X first.
    let to_y = DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2);
    let (rotation, spin_axis) = match facing {
        1 => (to_y * turn, to_y * axis),
        2 => (turn, DVec3::Z),
        _ => (turn, axis),
    };
    let uneven = (scale[0] - scale[1]).abs() > 1e-6 || (scale[0] - scale[2]).abs() > 1e-6;
    if facing == 2 && uneven && turn != DQuat::IDENTITY {
        r.note(
            out,
            Severity::Approximated,
            "mesh_scale",
            "a camera-facing mesh is scaled before its turn in Sparx, after it in the addon",
        );
    }
    d.p.mesh_pose = Some(IxMeshPose {
        rotation: rotation.normalize().to_array(),
        scale,
        spin_axis: spin_axis.to_array(),
        face_camera: facing == 2,
    });
}

/// `v`, or `fallback` when it is zero.
fn or(v: [f64; 3], fallback: [f64; 3]) -> [f64; 3] {
    match v == [0.0; 3] {
        true => fallback,
        false => v,
    }
}

const UP: [f64; 3] = [0.0, 1.0, 0.0];
const BACK: [f64; 3] = [0.0, 0.0, 1.0];

/// A mesh the importer can't read: the particles draw as sprites (reported).
fn unread_mesh(r: &Part<'_>, out: &mut MappedNode) {
    r.note(
        out,
        Severity::Approximated,
        "mesh",
        "the particle mesh is not a text mesh resource the importer reads (binary .res meshes \
         aren't); the particles draw as sprites",
    );
}
