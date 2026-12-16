//! Space transforms (Unreal's Transform nodes): points and directions from the object's space to
//! the world's and from the world's to the camera's, through the drawn instance's and the view's
//! matrices (`ShaderIn::model`, `view_matrix`; columns on the CPU, a column per row in Slang).

use crate::spec::{Fallback, OpSpec, PinTy, Res, out, reads};
use crate::value::Value;

/// `m` (columns) applied to (`v`, `w`).
fn apply(m: &[[f32; 4]; 4], v: &Value, w: f32) -> Value {
    let p = [v.at(0), v.at(1), v.at(2), w];
    let r = [0, 1, 2].map(|row| (0..4).map(|col| m[col][row] * p[col]).sum::<f32>());
    Value::of([r[0], r[1], r[2], 0.0], 3)
}

fn transform(
    op: &'static str,
    docs: &'static str,
    fallback: Fallback,
    eval: crate::spec::EvalFn,
    slang: &'static str,
) -> OpSpec {
    OpSpec {
        op,
        family: "transform",
        docs,
        inputs: vec![reads("value", PinTy::Vec3, fallback)],
        result: Res::Fixed(3),
        outputs: out(),
        eval,
        slang,
    }
}

pub(super) fn ops() -> Vec<OpSpec> {
    vec![
        transform(
            "transform.object_to_world",
            "A point in the object's space placed in the world (its origin when unconnected).",
            Fallback::Const([0.0; 4]),
            |c, a| apply(&c.input.model, &a[0], 1.0),
            "mul(float4({value}, 1.0), cx.i.model).xyz",
        ),
        transform(
            "transform.object_to_world_vector",
            "A direction in the object's space turned (and scaled) into the world's (its up axis \
             when unconnected).",
            Fallback::Const([0.0, 1.0, 0.0, 0.0]),
            |c, a| apply(&c.input.model, &a[0], 0.0),
            "mul(float4({value}, 0.0), cx.i.model).xyz",
        ),
        transform(
            "transform.world_to_view",
            "A world point in the camera's space (−z ahead; the surface's position when \
             unconnected).",
            Fallback::World,
            |c, a| apply(&c.input.view_matrix, &a[0], 1.0),
            "mul(float4({value}, 1.0), cx.i.view_matrix).xyz",
        ),
        transform(
            "transform.world_to_view_vector",
            "A world direction in the camera's space (the surface's normal when unconnected).",
            Fallback::Normal,
            |c, a| apply(&c.input.view_matrix, &a[0], 0.0),
            "mul(float4({value}, 0.0), cx.i.view_matrix).xyz",
        ),
        transform(
            "transform.view_to_world_vector",
            "A direction in the camera's space turned into the world's (its forward axis when \
             unconnected).",
            Fallback::Const([0.0, 0.0, -1.0, 0.0]),
            |c, a| apply(&c.input.inv_view_matrix, &a[0], 0.0),
            "mul(float4({value}, 0.0), cx.i.inv_view_matrix).xyz",
        ),
    ]
}
