//! Renderers: sprites (with flipbook cells and facing), meshes and ribbon trails, plus what
//! every renderer shares (its material and draw order).

use concordia_interchange::{IxAlphaMode, Severity};

use super::draft::Draft;
use super::keys;
use super::part::Part;
use crate::map::mappers::data_mesh;
use crate::map::view::MappedNode;

/// Reads the renderer `r` into `d`.
pub(super) fn renderer(mut r: Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    shared(&mut r, d, out);
    match r.kind().as_str() {
        "sprite_renderer" => sprite(&mut r, d, out),
        "mesh_renderer" => mesh(&mut r, d, out),
        "ribbon_renderer" => {
            let why = "Sparx ribbons join an emitter's particles in spawn order; trails behind \
                       each particle aren't one, so the particles draw as sprites";
            r.note(out, Severity::Approximated, "script", why);
            return r.finish(out, why);
        }
        other => {
            let why = format!("renderer {other} has no Sparx mapping; particles draw as sprites");
            r.note(out, Severity::Approximated, "script", why.clone());
            return r.finish(out, &why);
        }
    }
    r.finish(out, "the renderer has no such property to map");
}

/// The custom material and draw order every renderer has.
fn shared(r: &mut Part<'_>, d: &mut Draft, out: &mut MappedNode) {
    if let Some(m) = r.sub("custom_material") {
        d.p.material = Some(m.res.id());
    }
    r.consider(&["dynamic_param_defaults"]);
    if r.i("sort_order", 0) != 0 {
        r.note(
            out,
            Severity::Approximated,
            "sort_order",
            "Sparx doesn't order one effect's emitters",
        );
    }
}

/// A texture with no custom material has no Sparx material of its own (reported).
fn texture(r: &mut Part<'_>, d: &Draft, out: &mut MappedNode) {
    r.consider(&["texture_srgb"]);
    if r.has("texture") && d.p.material.is_none() {
        r.note(
            out,
            Severity::Approximated,
            "texture",
            "a renderer texture without a custom material has no Sparx material; sprites use the default",
        );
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
        2 => r.note(
            out,
            Severity::Approximated,
            "facing",
            "Sparx sprites don't face a fixed vector; they face the camera",
        ),
        3 => d.p.facing_axis = Some(r.v3("alignment_vector", [0.0, 1.0, 0.0])),
        _ => {}
    }
    if r.v2("pivot", [0.5; 2]) != [0.5; 2] {
        r.note(
            out,
            Severity::Approximated,
            "pivot",
            "Sparx sprites turn about their centre",
        );
    }
    d.p.soft_fade = r.f("soft_particle_distance", 0.0).max(0.0);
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
    match r.i("facing", 0) {
        1 => d.p.align_velocity = true,
        2 => r.note(
            out,
            Severity::Approximated,
            "facing",
            "Sparx mesh particles don't turn to the camera",
        ),
        _ => {}
    }
    if r.v3("mesh_rotation_degrees", [0.0; 3]) != [0.0; 3] {
        r.note(
            out,
            Severity::Approximated,
            "mesh_rotation_degrees",
            "Sparx draws the mesh unturned",
        );
    }
    if r.f("velocity_stretch", 0.0) > 0.0 {
        r.note(
            out,
            Severity::Approximated,
            "velocity_stretch",
            "Sparx mesh particles don't stretch along their velocity",
        );
    }
    let [x, y, z] = r.v3("mesh_scale", [1.0; 3]);
    if (x - y).abs() > 1e-6 || (x - z).abs() > 1e-6 {
        r.note(
            out,
            Severity::Approximated,
            "mesh_scale",
            "Sparx mesh particles scale uniformly, by the X scale",
        );
    }
    d.p.scale = d.p.scale.map(|s| s * x.abs());
}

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
