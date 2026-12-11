//! Inputs (the surface point), constants and named parameters (per material, or per instance).

use crate::instance::INSTANCE_FAMILY;
use crate::spec::Fallback;
use crate::spec::{Cx, OpSpec, PinTy, Res, Sel, float, out, outs, pin, reads};
use crate::value::Value;

fn input(
    op: &'static str,
    docs: &'static str,
    width: u8,
    eval: crate::spec::EvalFn,
    slang: &'static str,
) -> OpSpec {
    OpSpec {
        op,
        family: "input",
        docs,
        inputs: Vec::new(),
        result: Res::Fixed(width),
        outputs: out(),
        eval,
        slang,
    }
}

fn v2(v: [f32; 2]) -> Value {
    Value::of([v[0], v[1], 0.0, 0.0], 2)
}

fn v3(v: [f32; 3]) -> Value {
    Value::of([v[0], v[1], v[2], 0.0], 3)
}

/// A constant or parameter: its `value` passed along.
fn holder(
    op: &'static str,
    family: &'static str,
    docs: &'static str,
    ty: PinTy,
    d: [f32; 4],
) -> OpSpec {
    let width = ty.width().unwrap_or(1);
    OpSpec {
        op,
        family,
        docs,
        inputs: vec![pin("value", ty, d)],
        result: Res::Fixed(width),
        outputs: out(),
        eval: |c: &Cx, a: &[Value]| a[0].map(c.width, |x| x),
        slang: "{value}",
    }
}

pub(super) fn ops() -> Vec<OpSpec> {
    vec![
        input(
            "input.uv0",
            "The surface's first UV set.",
            2,
            |c, _| v2(c.input.uv0),
            "cx.i.uv0",
        ),
        input(
            "input.uv1",
            "The surface's second UV set (the first when the mesh has one).",
            2,
            |c, _| v2(c.input.uv1),
            "cx.i.uv1",
        ),
        input(
            "input.position",
            "World position.",
            3,
            |c, _| v3(c.input.world),
            "cx.i.world",
        ),
        input(
            "input.object_position",
            "Position in the object's own space.",
            3,
            |c, _| v3(c.input.object),
            "cx.i.object",
        ),
        input(
            "input.normal",
            "World normal of the surface (before any normal map).",
            3,
            |c, _| v3(c.input.normal),
            "cx.i.normal",
        ),
        input(
            "input.object_normal",
            "Normal in the object's own space.",
            3,
            |c, _| v3(c.input.object_normal),
            "cx.i.object_normal",
        ),
        input(
            "input.view",
            "Direction from the surface toward the camera (unit length).",
            3,
            |c, _| v3(c.input.view),
            "cx.i.view",
        ),
        input(
            "input.camera_position",
            "The camera's world position.",
            3,
            |c, _| v3(c.input.camera),
            "cx.i.camera",
        ),
        input(
            "input.object_world_position",
            "The object's origin in the world (Unreal's ObjectPositionWS).",
            3,
            |c, _| {
                v3([
                    c.input.model[3][0],
                    c.input.model[3][1],
                    c.input.model[3][2],
                ])
            },
            "cx.i.model[3].xyz",
        ),
        input(
            "input.camera_direction",
            "The camera's forward axis in the world (unit length).",
            3,
            |c, _| {
                let z = c.input.inv_view_matrix[2];
                v3([-z[0], -z[1], -z[2]])
            },
            "(-cx.i.inv_view_matrix[2].xyz)",
        ),
        input(
            "input.view_size",
            "The viewport's size in pixels (Unreal's ViewSize).",
            2,
            |c, _| v2(c.input.viewport),
            "cx.i.viewport",
        ),
        input(
            "input.camera_distance",
            "Distance from the camera to the surface.",
            1,
            |c, _| {
                let d = [0, 1, 2].map(|i| c.input.camera[i] - c.input.world[i]);
                Value::scalar((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
            },
            "length(cx.i.camera - cx.i.world)",
        ),
        input(
            "input.time",
            "Seconds since the world started (for animation).",
            1,
            |c, _| Value::scalar(c.input.time),
            "cx.i.time",
        ),
        input(
            "input.object_random",
            "A random number in 0..1, stable per object (vary copies).",
            1,
            |c, _| Value::scalar(c.input.random),
            "cx.i.random",
        ),
        OpSpec {
            outputs: outs(&[("out", Sel::All), ("rgb", Sel::Xyz), ("a", Sel::Comp(3))]),
            ..input(
                "input.vertex_color",
                "The mesh's vertex colour, linear RGBA (Unreal's VertexColor; white for a mesh \
                 without one).",
                4,
                |c, _| Value::of(c.input.color, 4),
                "cx.i.color",
            )
        },
        input(
            "input.instance_custom",
            "Four numbers each drawn instance carries (its MaterialParams' custom data; an \
             instanced mesh's per-instance data).",
            4,
            |c, _| Value::of(c.input.instance[crate::instance::INSTANCE_CUSTOM_ROW], 4),
            "cx.d.instance(0u)",
        ),
        holder(
            "const.float",
            "constant",
            "A number.",
            PinTy::Float,
            [0.0; 4],
        ),
        holder(
            "const.vec2",
            "constant",
            "Two numbers.",
            PinTy::Vec2,
            [0.0; 4],
        ),
        holder(
            "const.vec3",
            "constant",
            "Three numbers.",
            PinTy::Vec3,
            [0.0; 4],
        ),
        holder(
            "const.color",
            "constant",
            "A linear colour with alpha.",
            PinTy::Vec4,
            [1.0; 4],
        ),
        holder(
            "param.float",
            "param",
            "A named number, shown as a slider in the material tab.",
            PinTy::Float,
            [0.5, 0.0, 0.0, 0.0],
        ),
        holder(
            "param.color",
            "param",
            "A named colour, shown in the material tab.",
            PinTy::Vec4,
            [1.0; 4],
        ),
        holder(
            "instance.float",
            INSTANCE_FAMILY,
            "A named number each drawn instance may override (MaterialParams); `value` is the \
             default.",
            PinTy::Float,
            [0.5, 0.0, 0.0, 0.0],
        ),
        holder(
            "instance.vec2",
            INSTANCE_FAMILY,
            "Two named numbers each drawn instance may override; `value` is the default.",
            PinTy::Vec2,
            [0.0; 4],
        ),
        holder(
            "instance.vec3",
            INSTANCE_FAMILY,
            "Three named numbers each drawn instance may override; `value` is the default.",
            PinTy::Vec3,
            [0.0; 4],
        ),
        OpSpec {
            outputs: outs(&[("out", Sel::All), ("rgb", Sel::Xyz)]),
            ..holder(
                "instance.color",
                INSTANCE_FAMILY,
                "A named linear colour each drawn instance may override; `value` is the default \
                 (`rgb` without alpha).",
                PinTy::Vec4,
                [1.0; 4],
            )
        },
        OpSpec {
            op: "param.texture",
            family: "param",
            docs: "A named texture, shown as a slot in the material tab.",
            inputs: vec![reads("texture", PinTy::Texture, Fallback::Required)],
            result: Res::Texture,
            outputs: out(),
            eval: |_, a| a[0],
            slang: "{texture}",
        },
        OpSpec {
            op: "input.time_sine",
            family: "input",
            docs: "A wave from −1 to 1 over `period` seconds (pulsing and bobbing).",
            inputs: vec![float("period", 1.0)],
            result: Res::Fixed(1),
            outputs: out(),
            eval: |c, a| {
                let p = a[0].x();
                let t = if p == 0.0 { 0.0 } else { c.input.time / p };
                Value::scalar((t * std::f32::consts::TAU).sin())
            },
            slang: "(({period}) == 0.0 ? 0.0 : sin(cx.i.time / ({period}) * 6.28318530718))",
        },
    ]
}
