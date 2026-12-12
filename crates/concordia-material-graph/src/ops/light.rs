//! The light stage's inputs (M21 21.16, ADR-0441 6): one light at the surface point, as Godot's
//! `light()` sees it. Only drives of the light stage (`light.diffuse`, `light.specular`) may read
//! them; the GPU passes them as `li` (`ShaderLight` in `shader_lib.slang`).

use crate::spec::{Cx, OpSpec, Res, out};
use crate::value::Value;

/// The family of the light stage's inputs.
pub const LIGHT_FAMILY: &str = "light";

fn light(
    op: &'static str,
    docs: &'static str,
    width: u8,
    eval: crate::spec::EvalFn,
    slang: &'static str,
) -> OpSpec {
    OpSpec {
        op,
        family: LIGHT_FAMILY,
        docs,
        inputs: Vec::new(),
        result: Res::Fixed(width),
        outputs: out(),
        eval,
        slang,
    }
}

fn v3(v: [f32; 3]) -> Value {
    Value::of([v[0], v[1], v[2], 0.0], 3)
}

fn scalar(c: &Cx, f: impl Fn(&crate::ShaderLight) -> f32) -> Value {
    Value::scalar(f(&c.input.light))
}

pub(super) fn ops() -> Vec<OpSpec> {
    vec![
        light(
            "light.direction",
            "Unit direction from the surface toward the light (Godot's LIGHT).",
            3,
            |c, _| v3(c.input.light.direction),
            "li.direction",
        ),
        light(
            "light.color",
            "The light's colour × intensity reaching a surface facing it, before attenuation \
             (Godot's LIGHT_COLOR); a Lambert surface reflects N·L × colour × attenuation / π.",
            3,
            |c, _| v3(c.input.light.color),
            "li.color",
        ),
        light(
            "light.attenuation",
            "Distance (inverse square included), cone and shadow attenuation (Godot's ATTENUATION).",
            1,
            |c, _| scalar(c, |l| l.attenuation),
            "li.attenuation",
        ),
        light(
            "light.is_directional",
            "1 for the sun (a directional light), 0 for point and spot lights.",
            1,
            |c, _| scalar(c, |l| l.directional),
            "li.directional",
        ),
        light(
            "light.normal",
            "The slab's shading normal, after normal maps (Godot's NORMAL in light()).",
            3,
            |c, _| v3(c.input.light.normal),
            "li.normal",
        ),
        light(
            "light.albedo",
            "The slab's base colour (Godot's ALBEDO).",
            3,
            |c, _| v3(c.input.light.albedo),
            "li.albedo",
        ),
        light(
            "light.roughness",
            "The slab's roughness (Godot's ROUGHNESS).",
            1,
            |c, _| scalar(c, |l| l.roughness),
            "li.roughness",
        ),
        light(
            "light.metallic",
            "The slab's metallic (Godot's METALLIC).",
            1,
            |c, _| scalar(c, |l| l.metallic),
            "li.metallic",
        ),
        light(
            "light.specular",
            "The slab's dielectric specular amount (Godot's SPECULAR_AMOUNT).",
            1,
            |c, _| scalar(c, |l| l.specular),
            "li.specular",
        ),
    ]
}
