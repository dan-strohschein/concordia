//! The sky's and the fog volume's own inputs (M21 21.17, ADR-0441 7), read from
//! [`ShaderIn::domain`](crate::ShaderIn): each family is refused outside its domain.

use crate::domain::{FOG_FAMILY, SKY_FAMILY, UI_FAMILY, equirect_uv};
use crate::spec::{Cx, EvalFn, OpSpec, Res, out};
use crate::value::Value;

fn input(
    op: &'static str,
    family: &'static str,
    docs: &'static str,
    width: u8,
    eval: EvalFn,
    slang: &'static str,
) -> OpSpec {
    OpSpec {
        op,
        family,
        docs,
        inputs: Vec::new(),
        result: Res::Fixed(width),
        outputs: out(),
        eval,
        slang,
    }
}

/// Domain row `r`, `width` components wide.
fn row(c: &Cx, r: usize, width: u8) -> Value {
    Value::of(c.input.domain[r], width)
}

pub(super) fn ops() -> Vec<OpSpec> {
    vec![
        input(
            "ui.size",
            UI_FAMILY,
            "The widget's box size in pixels (M21 21.40; with `input.uv`, Godot's `UV * size`).",
            2,
            |c, _| row(c, 0, 2),
            "cx.i.domain[0].xy",
        ),
        input(
            "sky.eye_direction",
            SKY_FAMILY,
            "The direction from the camera toward this part of the sky (unit length; Godot's \
             EYEDIR).",
            3,
            |c, _| row(c, 0, 3),
            "cx.i.domain[0].xyz",
        ),
        input(
            "sky.sun_direction",
            SKY_FAMILY,
            "The direction toward the sun, the first directional light (unit length; straight up \
             without one).",
            3,
            |c, _| row(c, 1, 3),
            "cx.i.domain[1].xyz",
        ),
        input(
            "sky.sun_color",
            SKY_FAMILY,
            "The sun's linear colour times its illuminance in lux (black without one).",
            3,
            |c, _| row(c, 2, 3),
            "cx.i.domain[2].xyz",
        ),
        input(
            "sky.coords",
            SKY_FAMILY,
            "The panorama UV of the view direction (u 0.5 toward −Z, v 0 straight up; Godot's \
             SKY_COORDS).",
            2,
            |c, _| {
                let [u, v] = equirect_uv([
                    c.input.domain[0][0],
                    c.input.domain[0][1],
                    c.input.domain[0][2],
                ]);
                Value::of([u, v, 0.0, 0.0], 2)
            },
            "sg_equirect_uv(cx.i.domain[0].xyz)",
        ),
        input(
            "fog.uvw",
            FOG_FAMILY,
            "The point's place in the fog volume's box, 0..1 on each axis (Godot's UVW).",
            3,
            |c, _| row(c, 0, 3),
            "cx.i.domain[0].xyz",
        ),
        input(
            "fog.size",
            FOG_FAMILY,
            "The fog volume's size in metres (Godot's SIZE).",
            3,
            |c, _| row(c, 1, 3),
            "cx.i.domain[1].xyz",
        ),
        input(
            "fog.sdf",
            FOG_FAMILY,
            "Signed distance from the point to the volume's surface in metres, negative inside \
             (Godot's SDF).",
            1,
            |c, _| row(c, 2, 1),
            "cx.i.domain[2].x",
        ),
    ]
}
